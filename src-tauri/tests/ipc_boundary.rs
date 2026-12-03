//! Tests desde el borde IPC (ycp-3): invocan un comando `#[tauri::command]` REAL
//! tal como lo haría el frontend (`invoke("analyze_demo")`), en vez de llamar la
//! función Rust directo. Cubren que el comando está registrado en
//! `generate_handler!` (un comando ausente ahí falla en runtime, no en
//! compile-time) y que la serialización de la respuesta cruza el límite IPC
//! intacta.
//!
//! `analyze_demo` se eligió porque corre lógica de dominio real (ranking +
//! extremos top/bottom sobre datos de muestra, vía `Analysis::build`) sin
//! necesitar `AppHandle`/`State` (no toca SQLite ni red), lo que lo hace
//! invocable con `tauri::test::mock_builder` sin tener que mockear el `Db`.
//!
//! Es un test de INTEGRACIÓN (target `[[test]]`, no `#[cfg(test)]` en el lib) a
//! propósito: `tauri::test` linkea `comctl32!TaskDialogIndirect`, que solo
//! existe en la Common-Controls v6 activada por manifest. `build.rs` embebe ese
//! manifest en los targets de test vía `rustc-link-arg-tests`, que Cargo solo
//! aplica a targets `[[test]]`; dentro del harness unitario el exe muere al
//! cargar con STATUS_ENTRYPOINT_NOT_FOUND (0xc0000139).

use tauri::ipc::CallbackFn;
use tauri::test::{mock_builder, mock_context, noop_assets};
use tauri::webview::InvokeRequest;

fn invoke_request(cmd: &str) -> InvokeRequest {
    InvokeRequest {
        cmd: cmd.into(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: if cfg!(any(windows, target_os = "android")) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        }
        .parse()
        .unwrap(),
        body: tauri::ipc::InvokeBody::default(),
        headers: Default::default(),
        invoke_key: tauri::test::INVOKE_KEY.to_string(),
    }
}

/// Invoca `analyze_demo` real cruzando el borde IPC (no llama la función Rust
/// directo) y verifica que la respuesta trae el análisis con datos de muestra
/// bien armados: sin solapamiento top/bottom y totales consistentes con la
/// lógica de dominio (`sample()` + `Analysis::build`, misma que cubre
/// `analysis_build_no_solapa_top_y_bottom` a nivel unitario).
#[test]
fn analyze_demo_responde_via_ipc_real() {
    let app = mock_builder()
        .invoke_handler(tauri::generate_handler![sdp_desktop_lib::analyze_demo])
        .build(mock_context(noop_assets()))
        .expect("no se pudo construir la app mockeada");
    let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("no se pudo construir el webview mockeado");

    // `Analysis` solo deriva `Serialize` (viaja del backend al frontend, nunca
    // al revés), así que deserializamos a `serde_json::Value` genérico en vez
    // de sumarle un `Deserialize` que el tipo de producción no necesita.
    let body = tauri::test::get_ipc_response(&webview, invoke_request("analyze_demo"))
        .expect("analyze_demo debe responder Ok vía IPC");
    let analysis: serde_json::Value = body
        .deserialize()
        .expect("la respuesta debe deserializar a JSON");

    assert_eq!(
        analysis["total_commenters"], 4,
        "sample() define 4 comentaristas fijos"
    );
    assert_eq!(
        analysis["total_comments"], 9,
        "sample() define 9 comentarios"
    );
    assert_eq!(
        analysis["incomplete"], false,
        "el demo no ingiere nada; nunca corta por cuota"
    );
    let ids_of = |field: &str| -> std::collections::HashSet<String> {
        analysis[field]
            .as_array()
            .expect("top/bottom deben ser arrays")
            .iter()
            .map(|s| s["channel_id"].as_str().unwrap().to_string())
            .collect()
    };
    assert!(
        ids_of("top").is_disjoint(&ids_of("bottom")),
        "el contrato top ∩ bottom = ∅ debe sobrevivir el viaje por IPC"
    );
}

/// Un comando que existe como función Rust pero que alguien se olvidó de
/// sumar a `generate_handler!` falla SOLO en runtime (el compilador no lo
/// detecta). Este test fija esa señal: pedir un comando no registrado en
/// esta app mockeada debe volver `Err`, no colgarse ni paniquear.
#[test]
fn comando_no_registrado_falla_via_ipc_en_vez_de_colgarse() {
    let app = mock_builder()
        .invoke_handler(tauri::generate_handler![sdp_desktop_lib::analyze_demo])
        .build(mock_context(noop_assets()))
        .expect("no se pudo construir la app mockeada");
    let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("no se pudo construir el webview mockeado");

    let res = tauri::test::get_ipc_response(&webview, invoke_request("comando_inexistente"));
    assert!(
        res.is_err(),
        "invocar un comando no registrado debe fallar, no colgarse"
    );
}

/// The unanswered view crosses the IPC boundary with the shape the interface
/// reads: lowercase platforms, snake_case kinds and categories, and a summary
/// that agrees with the item list. Also checks the state is shared between
/// commands (`community_view` returns what `load_community_demo` loaded).
#[test]
fn community_view_cruza_el_borde_ipc_con_la_forma_que_lee_la_ui() {
    use sdp_desktop_lib::community_cmds::{self, CommunityState};

    let app = mock_builder()
        .manage(CommunityState::default())
        .invoke_handler(tauri::generate_handler![
            community_cmds::load_community_demo,
            community_cmds::community_view
        ])
        .build(mock_context(noop_assets()))
        .expect("no se pudo construir la app mockeada");
    let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("no se pudo construir el webview mockeado");

    let load: serde_json::Value =
        tauri::test::get_ipc_response(&webview, invoke_request("load_community_demo"))
            .expect("load_community_demo debe responder Ok")
            .deserialize()
            .unwrap();
    let items = load["items"].as_array().expect("items es un array");
    assert_eq!(load["summary"]["total"], items.len());
    assert!(!items.is_empty());
    let platforms: std::collections::HashSet<&str> = items
        .iter()
        .map(|i| i["platform"].as_str().unwrap())
        .collect();
    assert_eq!(platforms, ["youtube", "tiktok"].into_iter().collect());
    let first = &items[0];
    assert!(["new", "follow_up", "reply_to_mine"].contains(&first["kind"].as_str().unwrap()));
    assert!(first["content"].is_string() && first["message"]["text"].is_string());
    assert_eq!(load["sources"].as_array().unwrap().len(), 2);

    let again: serde_json::Value =
        tauri::test::get_ipc_response(&webview, invoke_request("community_view"))
            .expect("community_view debe responder Ok")
            .deserialize()
            .unwrap();
    assert_eq!(again["summary"]["total"], load["summary"]["total"]);
}

fn json_request(cmd: &str, body: serde_json::Value) -> InvokeRequest {
    let mut req = invoke_request(cmd);
    req.body = tauri::ipc::InvokeBody::Json(body);
    req
}

/// The whole external-source flow through the IPC boundary with a fake source (a
/// `node -e` script that writes invented comments): an unconfirmed command is
/// refused, the confirmation is tied to the exact command, a confirmed one runs in
/// the background and its output replaces the platform's comments.
#[test]
fn external_source_flow_via_ipc_with_a_fake_source() {
    use sdp_desktop_lib::community_cmds::{self, CommunityState};
    use sdp_desktop_lib::external_cmds::{self, ExternalState};
    use serde_json::json;

    let dir = std::env::temp_dir().join(format!("ch-ipc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("out.json");
    // Only this test reads the variable; it points the configuration into a temp folder.
    std::env::set_var("COMMUNITY_HANDLER_SOURCES", dir.join("sources.json"));

    let app = mock_builder()
        .manage(CommunityState::default())
        .manage(ExternalState::default())
        .invoke_handler(tauri::generate_handler![
            community_cmds::community_view,
            external_cmds::list_external_sources,
            external_cmds::preview_external_source,
            external_cmds::save_external_source,
            external_cmds::confirm_external_source,
            external_cmds::run_external_source,
            external_cmds::remove_external_source
        ])
        .build(mock_context(noop_assets()))
        .expect("no se pudo construir la app mockeada");
    let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("no se pudo construir el webview mockeado");
    let call = |cmd: &str, body: serde_json::Value| {
        tauri::test::get_ipc_response(&webview, json_request(cmd, body))
            .map(|b| b.deserialize::<serde_json::Value>().unwrap())
    };

    let comments = json!({
        "bajado": "2025-01-01T00:00:00Z",
        "posts": [{ "id": "p1", "descripcion": "Sample post", "comentarios": [
            { "id": "c1", "usuario": "user_a", "nombre": "User A", "es_mio": false,
              "texto": "great video", "fecha": "2025-01-01T00:00:00Z", "likes": 1, "respuestas": [] }
        ]}]
    });
    let script = format!(
        "require('fs').writeFileSync(process.argv[1], {})",
        serde_json::to_string(&comments.to_string()).unwrap()
    );
    let source = json!({
        "platform": "tiktok", "label": "Fake", "program": "node",
        "args": ["-e", script, out.to_string_lossy()],
        "cwd": null, "output": out.to_string_lossy(), "format": "tiktok", "timeout_secs": 30
    });

    // Nothing configured yet.
    let list = call("list_external_sources", json!({})).unwrap();
    assert_eq!(list["sources"].as_array().unwrap().len(), 0);

    // A shell is refused by the preview and by the save.
    let shell = json!({ "platform": "tiktok", "program": "cmd", "args": [], "output": "o", "format": "tiktok" });
    assert!(call(
        "preview_external_source",
        json!({ "source": shell.clone() })
    )
    .unwrap()["error"]
        .is_string());
    assert!(call("save_external_source", json!({ "source": shell })).is_err());

    // Saved but not confirmed: it cannot run.
    let preview = call(
        "preview_external_source",
        json!({ "source": source.clone() }),
    )
    .unwrap();
    assert!(preview["error"].is_null());
    let fingerprint = preview["fingerprint"].as_str().unwrap().to_string();
    let saved = call("save_external_source", json!({ "source": source })).unwrap();
    assert_eq!(saved["sources"][0]["confirmed"], false);
    assert!(call("run_external_source", json!({ "platform": "tiktok" })).is_err());

    // A confirmation for a different command is refused; the right one works.
    assert!(call(
        "confirm_external_source",
        json!({ "platform": "tiktok", "fingerprint": "0000" })
    )
    .is_err());
    let confirmed = call(
        "confirm_external_source",
        json!({ "platform": "tiktok", "fingerprint": fingerprint }),
    )
    .unwrap();
    assert_eq!(confirmed["sources"][0]["confirmed"], true);

    // Run: it returns at once, the data shows up when the process ends.
    call("run_external_source", json!({ "platform": "tiktok" })).expect("a confirmed command runs");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let list = call("list_external_sources", json!({})).unwrap();
        let state = list["sources"][0]["state"]["state"]
            .as_str()
            .unwrap()
            .to_string();
        if state == "succeeded" {
            break;
        }
        assert!(
            state == "running" || state == "idle",
            "the fake source must not fail: {list}"
        );
        assert!(
            std::time::Instant::now() < deadline,
            "the run did not finish in time"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let view = call("community_view", json!({})).unwrap();
    assert_eq!(view["summary"]["total"], 1);
    assert_eq!(view["items"][0]["message"]["user"], "user_a");

    // Editing the command (even one argument) drops the confirmation.
    let mut edited = saved["sources"][0]["source"].clone();
    edited["args"].as_array_mut().unwrap().push(json!("extra"));
    let resaved = call("save_external_source", json!({ "source": edited })).unwrap();
    assert_eq!(resaved["sources"][0]["confirmed"], false);

    let removed = call("remove_external_source", json!({ "platform": "tiktok" })).unwrap();
    assert_eq!(removed["sources"].as_array().unwrap().len(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}
