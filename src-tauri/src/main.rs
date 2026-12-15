#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod accounts;
mod bridge;
mod catalog;
mod diagnostic;
mod env_config;
mod network;
mod routes;
mod usage;
mod vault;
mod win32;
fn main() {
    if std::env::args().nth(1).as_deref() == Some("--bridge") {
        if bridge::run_from_stdin().is_err() {
            std::process::exit(1);
        }
        return;
    }
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            catalog::catalog,
            diagnostic::test_gpt,
            env_config::get_env_status,
            env_config::save_env_config,
            routes::static_routes,
            usage::read_usage,
            network::test_proxy,
            network::save_proxy,
            network::undo_proxy,
            accounts::vault_list,
            accounts::vault_capture_existing,
            accounts::vault_update_account,
            accounts::vault_import_credential_file,
            accounts::vault_import_credential_files,
            accounts::vault_login_new,
            accounts::vault_login_start,
            accounts::vault_login_poll,
            accounts::vault_login_submit_code,
            accounts::vault_login_reopen_browser,
            accounts::vault_login_cancel,
            accounts::vault_switch_cli,
            accounts::vault_sync_to_t3,
            accounts::vault_remove_from_t3,
            accounts::vault_delete_account,
            accounts::vault_batch_set_route,
            accounts::vault_batch_sync_to_t3,
            accounts::vault_batch_delete,
            accounts::vault_undo_t3,
            accounts::vault_pick_file,
            accounts::vault_pick_files,
            accounts::vault_pick_folder,
            accounts::vault_export_bundle,
            accounts::vault_export_external,
            accounts::vault_inspect_bundle,
            accounts::vault_import_bundle
        ])
        .run(tauri::generate_context!())
        .expect("desktop startup failed");
}
