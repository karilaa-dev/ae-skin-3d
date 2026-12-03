//! Browser entry point and OS services for the shared GPUI editor.
use crate::{assets::Assets, session::Session, ui};
use anyhow::{Result, anyhow};
use js_sys::{Array, Uint8Array};
use std::borrow::Cow;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/src/browser_io.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = pickFiles)]
    async fn pick(accept: &str, multiple: bool) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = downloadFile)]
    fn save_file(name: &str, media_type: &str, bytes: &[u8]) -> Result<(), JsValue>;
    #[wasm_bindgen(catch, js_name = copyImage)]
    async fn copy_image(bytes: Uint8Array) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = setUnsaved)]
    pub(crate) fn set_unsaved(dirty: bool);
}

pub(crate) async fn pick_files(accept: &str, multiple: bool) -> Result<Vec<(String, Vec<u8>)>> {
    let files = pick(accept, multiple).await.map_err(browser_error)?;
    Array::from(&files)
        .iter()
        .map(|value| {
            let entry = Array::from(&value);
            let name = entry
                .get(0)
                .as_string()
                .ok_or_else(|| anyhow!("Missing filename"))?;
            Ok((name, Uint8Array::new(&entry.get(1)).to_vec()))
        })
        .collect()
}

pub(crate) fn download(name: &str, media_type: &str, bytes: &[u8]) -> Result<()> {
    save_file(name, media_type, bytes).map_err(browser_error)
}

pub(crate) async fn clipboard_image(bytes: &[u8]) -> Result<()> {
    copy_image(Uint8Array::from(bytes))
        .await
        .map_err(browser_error)?;
    Ok(())
}

fn browser_error(error: JsValue) -> anyhow::Error {
    anyhow!("{}", js_sys::Error::from(error).to_string())
}

#[wasm_bindgen(js_name = startEditor)]
pub async fn start_editor() -> Result<(), JsValue> {
    gpui_kit::platform::web_init();
    let session = Session::load_browser()
        .await
        .map_err(|e| JsValue::from_str(&format!("{e:#}")))?;
    gpui_kit::platform::single_threaded_web()
        .with_assets(Assets)
        .run(move |cx| {
            let open = || -> Result<()> {
                cx.text_system()
                    .add_fonts(vec![Cow::Borrowed(include_bytes!(
                        "../assets/fonts/NotoSans-Regular.ttf"
                    ))])?;
                gpui_kit::init(cx);
                ui::open_editor(session, cx)?;
                Ok(())
            };
            let result = open();
            if let Some(status) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id("startup"))
            {
                match result {
                    Ok(()) => status.remove(),
                    Err(error) => status
                        .set_text_content(Some(&format!("Could not open the editor: {error:#}"))),
                }
            }
        });
    Ok(())
}
