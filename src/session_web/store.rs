use super::*;
use wasm_bindgen::prelude::*;

const LIBRARY: &str = "ae-skin-3d.library.v2";
const SETTINGS: &str = "ae-skin-3d.settings.v2";

#[wasm_bindgen(module = "/src/session_web/storage.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = prepareWrites)]
    async fn prepare_writes() -> std::result::Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = canWrite)]
    fn can_write() -> bool;
    #[wasm_bindgen(catch, js_name = readLegacyLibrary)]
    async fn read_legacy_library() -> std::result::Result<JsValue, JsValue>;
}

fn browser_error(value: JsValue) -> anyhow::Error {
    let message = js_sys::Reflect::get(&value, &JsValue::from_str("message"))
        .ok()
        .and_then(|s| s.as_string())
        .or_else(|| value.as_string());
    anyhow::anyhow!(
        "{}",
        message.unwrap_or_else(|| "Browser storage is unavailable".into())
    )
}

fn storage() -> Result<web_sys::Storage> {
    web_sys::window()
        .context("Missing browser window")?
        .local_storage()
        .map_err(browser_error)?
        .context("Browser storage is unavailable")
}

pub(super) fn read_settings() -> Result<Settings> {
    let json = storage()?.get_item(SETTINGS).map_err(browser_error)?;
    json.map_or_else(
        || Ok(Settings::default()),
        |s| Settings::from_reader(s.as_bytes()),
    )
}

pub(super) fn write_settings(settings: &Settings) -> Result<()> {
    storage()?
        .set_item(SETTINGS, &serde_json::to_string(settings)?)
        .map_err(browser_error)
}

#[derive(Clone, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub(super) struct StoredSkin {
    pub png: String,
    pub model: String,
}

impl StoredSkin {
    pub fn new(png: &[u8], model: &str) -> Self {
        Self {
            png: STANDARD.encode(png),
            model: model.into(),
        }
    }
    pub fn bytes(&self) -> Result<Vec<u8>> {
        Ok(STANDARD.decode(&self.png)?)
    }
}

#[derive(Clone, Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub(super) struct Library {
    pub files: BTreeMap<PathBuf, StoredSkin>,
    pub folders: BTreeSet<PathBuf>,
    pub models: BTreeMap<String, (String, String)>,
    pub selected: Option<PathBuf>,
}

pub(super) fn read() -> Result<Option<String>> {
    storage()?.get_item(LIBRARY).map_err(browser_error)
}

pub(super) fn persist(expected: Option<&str>, library: &Library) -> Result<String> {
    let encoded = serde_json::to_string(library)?;
    let store = storage()?;
    ensure!(
        can_write(),
        "Another editor tab is using the library. Try saving again in this tab."
    );
    ensure!(
        store.get_item(LIBRARY).map_err(browser_error)?.as_deref() == expected,
        "The browser library changed in another tab. Refresh the library before saving."
    );
    store
        .set_item(LIBRARY, &encoded)
        .map_err(browser_error)
        .context("Could not save the browser library. Download your edits to keep a copy")?;
    Ok(encoded)
}

impl Library {
    fn starter() -> Self {
        let mut library = Self::default();
        let path = Path::new(ROOT).join("Steve.png");
        library
            .files
            .insert(path.clone(), StoredSkin::new(library::STARTER_SKIN, STEVE));
        library.selected = Some(path);
        library
    }
}

pub(super) struct Loaded {
    pub library: Library,
    pub snapshot: Option<String>,
    pub storage_error: Option<String>,
}

impl Loaded {
    fn existing(json: String) -> Result<Self> {
        Ok(Self {
            library: serde_json::from_str(&json)?,
            snapshot: Some(json),
            storage_error: None,
        })
    }
    fn temporary(library: Library, error: anyhow::Error) -> Self {
        Self {
            library,
            snapshot: None,
            storage_error: Some(format!(
                "Browser storage unavailable: {error:#}. Download your skins to keep them."
            )),
        }
    }
}

pub(super) async fn load() -> Loaded {
    async fn open() -> Result<Loaded> {
        prepare_writes().await.map_err(browser_error)?;
        if let Some(snapshot) = read()? {
            return Loaded::existing(snapshot);
        }
        let migrated = read_legacy_library()
            .await
            .map_err(browser_error)?
            .as_string();
        let library = if let Some(json) = migrated {
            serde_json::from_str(&json)?
        } else {
            Library::starter()
        };
        // Another tab can finish migration while the IndexedDB read is pending.
        if let Some(snapshot) = read()? {
            return Loaded::existing(snapshot);
        }
        Ok(match persist(None, &library) {
            Ok(snapshot) => Loaded {
                library,
                snapshot: Some(snapshot),
                storage_error: None,
            },
            // Show all imported skins even when this origin's storage quota is full.
            Err(error) => Loaded::temporary(library, error),
        })
    }
    open()
        .await
        .unwrap_or_else(|error| Loaded::temporary(Library::starter(), error))
}
