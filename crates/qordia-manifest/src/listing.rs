//! What an app tells other FDC3 apps about itself.

use qordia_core::Limit;
use qordia_types::manifest_v1 as record;
use url::Url;

use crate::check::within;
use crate::error::{Issue, Issues};
use crate::location::Base;
use crate::model::Listing;

/// An icon or a screenshot, whose `src` other apps load.
trait Image: Clone {
    fn src(&mut self) -> &mut String;
}

impl Image for record::Icon {
    fn src(&mut self) -> &mut String {
        &mut self.src
    }
}

impl Image for record::Screenshot {
    fn src(&mut self) -> &mut String {
        &mut self.src
    }
}

/// The listing of `record`, with every image URL resolved. `at` names a field of the app,
/// such as `apps[0].icons`.
pub(crate) fn check(
    record: &record::App,
    at: &impl Fn(&str) -> String,
    base: &Base,
    issues: &mut Issues,
) -> Listing {
    Listing {
        version: record.version.clone(),
        tooltip: record.tooltip.clone(),
        description: record.description.clone(),
        icons: images(&record.icons, &at("icons"), base, issues),
        screenshots: images(&record.screenshots, &at("screenshots"), base, issues),
    }
}

/// `images`, found at `path`, with each `src` resolved to a network URL.
fn images<T: Image>(images: &[T], path: &str, base: &Base, issues: &mut Issues) -> Vec<T> {
    let fix = format!("list at most {} images", Limit::ImagesPerApp.max());
    if !within(path, images.len(), Limit::ImagesPerApp, &fix, issues) {
        return Vec::new();
    }
    let mut resolved = Vec::with_capacity(images.len());
    for (j, image) in images.iter().enumerate() {
        let mut image = image.clone();
        let url = network_url(base, image.src(), &format!("{path}[{j}].src"));
        if let Some(url) = issues.keep(url) {
            *image.src() = url.into();
            resolved.push(image);
        }
    }
    resolved
}

/// Resolves `raw`, found at `path`, to a URL that other apps can load.
fn network_url(base: &Base, raw: &str, path: &str) -> Result<Url, Issue> {
    let url = base.resolve(raw, path)?;
    if url.scheme() == "file" {
        let problem = format!("`{raw}` is a local file, which other apps cannot load");
        let fix = "host the image and use its https URL";
        return Err(Issue::new(path, problem, fix));
    }
    Ok(url)
}
