use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use gpui::{App, Asset, Image, ImageCacheError, ImageFormat, ImageSource, RenderImage, SharedUri};
use url::Url;

pub(super) fn source(base: Option<&Url>, uri: &SharedUri) -> ImageSource {
    let url = Url::options().base_url(base).parse(uri.as_ref()).ok();
    ImageSource::Custom(Arc::new(move |window, cx| match &url {
        Some(url) => window.use_asset::<ReleaseImage>(url, cx),
        None => Some(Err(ImageCacheError::Asset(
            "Invalid release image URL".into(),
        ))),
    }))
}

struct ReleaseImage;

impl Asset for ReleaseImage {
    type Source = Url;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(url: Url, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move { Ok(load_image(url).await?.to_image_data(renderer)?) }
    }
}

async fn load_image(url: Url) -> Result<Image> {
    let bytes = match url.scheme() {
        "https" => crate::network::runtime()?
            .spawn(mcskin_library::release_image(url))
            .await
            .context("Release image download stopped")??,
        "data" => {
            let data =
                data_url::DataUrl::process(url.as_str()).context("Invalid embedded image")?;
            data.decode_to_vec().context("Invalid image data")?.0
        }
        _ => bail!("Unsupported release image URL"),
    };
    let format = match image::guess_format(&bytes) {
        Ok(format) => ImageFormat::from_mime_type(format.to_mime_type())
            .context("Unsupported release image format")?,
        Err(_) => ImageFormat::Svg,
    };
    Ok(Image::from_bytes(format, bytes))
}
