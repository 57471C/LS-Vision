mod app_db;
mod barcode;
mod bom;
mod bom_sql;
mod camera;
mod catalog;
mod catalogue;
mod detect;
mod dinov2;
mod frame;
mod inference;
mod inference_ep;
mod local_config;
mod marker;
mod metrology;
mod part_size;
mod results;
mod sam;
mod training;
mod vision;

use std::sync::{Arc, Mutex};

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            app.manage(frame::FrameState {
                latest: Arc::new(Mutex::new(None)),
            });
            if let Ok(dir) = app.path().app_data_dir() {
                local_config::set_app_data_dir(dir);
            }
            // Register an empty store immediately so commands never block on startup;
            // heavy ONNX model and SQLite catalogue loads run off the main setup thread.
            app.manage(catalog::CatalogStore::empty_installed());
            tauri::async_runtime::spawn_blocking(|| {
                // Optional. A missing file logs a warning and leaves YOLO detection alone.
                dinov2::load_on_startup();
                // Optional. Missing SAM files leave the sessions unloaded and YOLO/DINOv2 alone.
                sam::load_on_startup();
                catalogue::load_on_startup();
                // A missing catalogue warns and leaves the match list empty.
                let _ = catalog::CatalogStore::open();
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            local_config::load_local_config,
            local_config::save_local_config,
            local_config::list_vision_models,
            local_config::models_folder,
            local_config::open_models_folder,
            local_config::set_active_model,
            local_config::update_model,
            marker::list_marker_models,
            marker::download_marker_model,
            bom::load_bom_json,
            bom::post_bom_api,
            bom::post_inventory_descriptions,
            bom::inspect_bom,
            barcode::decode_barcode,
            camera::list_cameras,
            camera::list_camera_modes,
            camera::capture_snapshot,
            camera::capture_preview,
            camera::set_camera_focus,
            camera::set_camera_autofocus,
            camera::set_camera_exposure,
            camera::set_camera_gain,
            camera::save_camera_exposure_gain,
            camera::apply_pylon_settings,
            training::default_training_folder,
            training::check_training_folder,
            training::pick_training_folder,
            training::suggest_training_filename,
            training::save_training_image,
            training::save_detect_labels,
            detect::detect_image,
            detect::detect_live_frame,
            detect::match_live_box_dino,
            detect::benchmark_detect,
            detect::model_class_names,
            dinov2::dinov2_status,
            sam::sam_status,
            dinov2::dino_model_status,
            dinov2::set_dino_model,
            catalogue::import_catalogue,
            catalogue::finish_catalogue_replace,
            catalogue::cancel_catalogue_replace,
            catalogue::list_catalogue,
            catalogue::delete_catalogue_part,
            catalogue::delete_catalogue_crops,
            catalogue::reassign_catalogue_crops,
            catalogue::reorder_catalogue_crops,
            catalogue::set_catalogue_tolerance,
            catalogue::preview_catalogue_crop,
            catalogue::suggest_catalogue_crop,
            catalogue::save_catalogue_crop,
            catalog::match_box_dino,
            dinov2::embed_marquee,
            dinov2::clear_marquee_reference,
            dinov2::release_preview_frame,
            inference_ep::inference_status,
            inference_ep::set_inference_ep,
            inference_ep::set_use_openvino,
            results::save_result,
            results::post_inspection_result,
            results::list_results,
            results::delete_result,
            results::result_image
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
