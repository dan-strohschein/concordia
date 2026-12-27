//! A macOS app's `Info.plist`.

use std::fmt::Write as _;

use super::plan::Plan;
use crate::error::PackageError;

/// The icon's file name in `Contents/Resources`.
pub(super) const ICON_FILE: &str = "icon.icns";

/// The oldest macOS the Metal backend supports (ADR-0040).
const MINIMUM_MACOS: &str = "14.0";

/// What an app says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AppInfo {
    name: String,
    executable: String,
    identifier: String,
    version: String,
}

impl AppInfo {
    /// The app of `game` laid out as `plan`, identified by `identifier` or the game's name.
    pub(super) fn new(
        plan: &Plan,
        game: &str,
        version: &str,
        identifier: Option<&str>,
    ) -> Result<Self, PackageError> {
        let identifier = match identifier {
            Some(given) => given.to_owned(),
            None => format!("dev.concordia.{}", identifier_segment(&plan.slug)),
        };
        if !is_identifier(&identifier) {
            return Err(PackageError::Bundle(format!(
                "bundle identifier {identifier:?} must be dot-separated words of ASCII letters, \
                 digits and dashes"
            )));
        }
        Ok(Self {
            name: game.to_owned(),
            executable: plan.slug.clone(),
            identifier,
            version: numeric_version(version),
        })
    }

    /// The property list.
    pub(super) fn to_plist(&self) -> String {
        let strings = [
            ("CFBundleDevelopmentRegion", "en"),
            ("CFBundleDisplayName", &self.name),
            ("CFBundleExecutable", &self.executable),
            ("CFBundleIconFile", ICON_FILE),
            ("CFBundleIdentifier", &self.identifier),
            ("CFBundleInfoDictionaryVersion", "6.0"),
            ("CFBundleName", &self.name),
            ("CFBundlePackageType", "APPL"),
            ("CFBundleShortVersionString", &self.version),
            ("CFBundleVersion", &self.version),
            ("LSApplicationCategoryType", "public.app-category.games"),
            ("LSMinimumSystemVersion", MINIMUM_MACOS),
        ];
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
             \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\">\n<dict>\n",
        );
        for (key, value) in strings {
            let _ = writeln!(
                out,
                "\t<key>{key}</key>\n\t<string>{}</string>",
                escape(value)
            );
        }
        out.push_str("\t<key>NSHighResolutionCapable</key>\n\t<true/>\n</dict>\n</plist>\n");
        out
    }
}

/// The leading `a.b.c` of `version` (macOS takes numbers only), `0` when there is none.
fn numeric_version(version: &str) -> String {
    let numbers: Vec<&str> = version
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .next()
        .unwrap_or_default()
        .split('.')
        .filter(|n| !n.is_empty())
        .take(3)
        .collect();
    match numbers.is_empty() {
        true => "0".into(),
        false => numbers.join("."),
    }
}

fn identifier_segment(slug: &str) -> String {
    slug.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

fn is_identifier(text: &str) -> bool {
    text.split('.')
        .all(|word| !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

/// `text` for an XML element: markup escaped, control characters dropped.
fn escape(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .fold(String::new(), |mut out, c| {
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                c => out.push(c),
            }
            out
        })
}
