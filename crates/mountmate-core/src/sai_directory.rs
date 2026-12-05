//! Untrusted directory coordinates from a protocol launch or a local IPC message.
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Url;

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
#[error("Invalid SAI directory link")]
pub struct InvalidSaiDirectory;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Coordinates")]
pub struct SaiDirectory {
    site_id: String,
    root: String,
    subpath: String,
}

impl std::fmt::Debug for SaiDirectory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SaiDirectory")
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Coordinates {
    site_id: String,
    root: String,
    subpath: String,
}

impl SaiDirectory {
    pub fn from_uri(uri: &str) -> Result<Self, InvalidSaiDirectory> {
        // Check the literal endpoint too: a URL parser may otherwise remove
        // control characters, empty credentials or dot segments before validation.
        if !(uri.starts_with("ssh-mountmate://open?") || uri.starts_with("ssh-mountmate://open/?"))
            || uri.ends_with(' ')
            || uri.chars().any(char::is_control)
        {
            return Err(InvalidSaiDirectory);
        }
        let url = Url::parse(uri).map_err(|_| InvalidSaiDirectory)?;
        if url.fragment().is_some() {
            return Err(InvalidSaiDirectory);
        }
        let mut site = None;
        let mut root = None;
        let mut subpath = None;
        for field in url.query().ok_or(InvalidSaiDirectory)?.split('&') {
            let (name, value) = field.split_once('=').ok_or(InvalidSaiDirectory)?;
            let dest = match name {
                "site" => &mut site,
                "root" => &mut root,
                "subpath" => &mut subpath,
                _ => return Err(InvalidSaiDirectory),
            };
            if dest.replace(decode(value)?).is_some() {
                return Err(InvalidSaiDirectory);
            }
        }
        Coordinates {
            site_id: site.ok_or(InvalidSaiDirectory)?,
            root: root.ok_or(InvalidSaiDirectory)?,
            subpath: subpath.ok_or(InvalidSaiDirectory)?,
        }
        .try_into()
    }

    pub fn site_id(&self) -> &str {
        &self.site_id
    }

    pub fn root(&self) -> &str {
        &self.root
    }

    pub fn subpath(&self) -> &str {
        &self.subpath
    }
}

impl TryFrom<Coordinates> for SaiDirectory {
    type Error = InvalidSaiDirectory;

    fn try_from(c: Coordinates) -> Result<Self, Self::Error> {
        if !c
            .site_id
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric())
            || c.site_id.len() > 128
            || !c
                .site_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
            || !valid_root_id(&c.root)
            || (!c.subpath.is_empty() && !c.subpath.split('/').all(portable_component))
        {
            return Err(InvalidSaiDirectory);
        }
        Ok(Self {
            site_id: c.site_id,
            root: c.root,
            subpath: c.subpath,
        })
    }
}

/// Decode application/x-www-form-urlencoded values without repairing invalid UTF-8.
fn decode(value: &str) -> Result<String, InvalidSaiDirectory> {
    let bytes = value.as_bytes();
    for (i, byte) in bytes.iter().enumerate() {
        if *byte == b'%'
            && !(bytes.get(i + 1).is_some_and(u8::is_ascii_hexdigit)
                && bytes.get(i + 2).is_some_and(u8::is_ascii_hexdigit))
        {
            return Err(InvalidSaiDirectory);
        }
    }
    percent_decode_str(&value.replace('+', " "))
        .decode_utf8()
        .map(|v| v.into_owned())
        .map_err(|_| InvalidSaiDirectory)
}

pub fn valid_root_id(value: &str) -> bool {
    // The server publishes an opaque SHA-256 ID for each scoped root.
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

fn portable_component(s: &str) -> bool {
    if s.is_empty()
        || s.ends_with([' ', '.'])
        || s.chars()
            .any(|c| c.is_control() || r#"\<>:"|?*"#.contains(c))
    {
        return false;
    }
    // Windows interprets these stems as devices even when an extension is present.
    let stem = s
        .split('.')
        .next()
        .unwrap_or(s)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return false;
    }
    !stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| {
            matches!(
                n,
                "1" | "2"
                    | "3"
                    | "4"
                    | "5"
                    | "6"
                    | "7"
                    | "8"
                    | "9"
                    | "\u{b9}"
                    | "\u{b2}"
                    | "\u{b3}"
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_command::AppCommand;

    const ROOT: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn accepts_exact_named_coordinates_and_decodes_once() {
        let query = format!("subpath=caf%C3%A9%2Fteam+%2B+%252F&root={ROOT}&site=site-a");
        let target = SaiDirectory::from_uri(&format!("ssh-mountmate://open?{query}")).unwrap();
        assert_eq!(
            SaiDirectory::from_uri(&format!("ssh-mountmate://open/?{query}")).unwrap(),
            target
        );
        assert_eq!(target.site_id(), "site-a");
        assert_eq!(target.root(), ROOT);
        assert_eq!(target.subpath(), "caf\u{e9}/team + %2F");
        let command = AppCommand::OpenSaiDirectory(target);
        assert_eq!(format!("{command:?}"), "OpenSaiDirectory(SaiDirectory)");
        let encoded = serde_json::to_string(&command).unwrap();
        assert_eq!(
            serde_json::from_str::<AppCommand>(&encoded).unwrap(),
            command
        );
        assert!(
            SaiDirectory::from_uri(&format!(
                "ssh-mountmate://open?site=site-a&root={ROOT}&subpath="
            ))
            .is_ok()
        );
    }

    #[test]
    fn rejects_other_endpoints_and_query_shapes() {
        for template in [
            "ssh-mountmate://guest@open?site=s&root=ROOT&subpath=",
            "ssh-mountmate://open:22?site=s&root=ROOT&subpath=",
            "ssh-mountmate://elsewhere/?site=s&root=ROOT&subpath=",
            "ssh-mountmate://open//?site=s&root=ROOT&subpath=",
            "ssh-mountmate://open/folder/../?site=s&root=ROOT&subpath=",
            "ssh-mountmate://open?site=s&root=ROOT&subpath=#",
            "ssh-mountmate://open?site=s&root=ROOT&subpath=&host=elsewhere",
            "ssh-mountmate://open?site=s&root=ROOT&subpath=&token=x",
            "ssh-mountmate://open?site=s&root=ROOT",
            "ssh-mountmate://open?site=s&root=ROOT&subpath=&root=ROOT",
            "ssh-mountmate://open?site=s&root=ROOT&subpath=bad%2",
            "ssh-mountmate://open?site=s&root=ROOT&subpath=%FF",
            "ssh-mountmate://open?site=s&root=ROOT&subpath=dir ",
            "ssh-mountmate://open?site=s&root=%2Fdata&subpath=",
            "ssh-mountmate://open?site=s&root=short-id&subpath=",
        ] {
            assert!(SaiDirectory::from_uri(&template.replace("ROOT", ROOT)).is_err());
        }
        assert!(
            SaiDirectory::from_uri(&format!(
                "ssh-mountmate://open?site=s&root={}&subpath=",
                ROOT.to_ascii_uppercase()
            ))
            .is_err()
        );
    }

    #[test]
    fn rejects_unsafe_components_from_uri_and_ipc() {
        for path in [
            "..",
            "../dir",
            "a/./b",
            "//server/share",
            "/root",
            r"a\dir",
            "C:folder",
            "a\0b",
            "dir/NUL.txt",
            "AUX",
            "dir/COM\u{b3}",
            "tail.",
            "trailing ",
            "name:stream",
        ] {
            let query: String = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("site", "s")
                .append_pair("root", ROOT)
                .append_pair("subpath", path)
                .finish();
            assert!(SaiDirectory::from_uri(&format!("ssh-mountmate://open?{query}")).is_err());
            assert!(
                serde_json::from_value::<AppCommand>(serde_json::json!({
                    "action": "open_sai_directory", "site_id": "s", "root": ROOT, "subpath": path
                }))
                .is_err()
            );
        }
        assert!(serde_json::from_value::<AppCommand>(serde_json::json!({
            "action": "open_sai_directory", "site_id": "s", "root": ROOT, "subpath": "", "host": "other"
        })).is_err());
    }
}
