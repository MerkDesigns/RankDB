//! `Battle.net.config`: the launcher signs in to the first email in `Client.SavedAccountNames`, a
//! comma-separated list. It keeps only a few emails, but the logins of accounts that drop off the
//! list stay (checked 2026-12-28), so an email that isn't listed can simply be put back.

use serde::Serialize;
use serde_json::{ser::PrettyFormatter, Value};
use std::{fs, path::Path};

/// The email Battle.net signs in to. No config yet means none.
pub fn current_email(path: &Path) -> Result<Option<String>, String> {
    if !path.exists() {
        return Ok(None);
    }
    Ok(emails_in(&load(path)?).into_iter().next())
}

/// Puts `email` first and keeps the other saved emails behind it. The config as it was stays in
/// `backup`.
pub fn set_current(path: &Path, backup: &Path, email: &str) -> Result<(), String> {
    if !path.exists() {
        return Err(crate::text::text("errors.battlenet.noSettings").into());
    }
    let email = email.trim();
    // The list's separator can't be part of an email.
    if email.is_empty() || email.contains(|c: char| c == ',' || c.is_control()) {
        return Err(crate::text::text("errors.battlenet.invalidEmail").into());
    }
    let mut config = load(path)?;
    let mut emails = emails_in(&config);
    emails.retain(|saved| !same_email(saved, email));
    emails.insert(0, email.to_owned());

    let unexpected = || crate::text::text("errors.battlenet.unexpectedSettings").to_string();
    let client = config.as_object_mut().ok_or_else(unexpected)?.entry("Client").or_insert_with(|| Value::Object(Default::default()));
    client.as_object_mut().ok_or_else(unexpected)?.insert("SavedAccountNames".into(), emails.join(",").into());

    let failed = |error: String| crate::text::format("errors.battlenet.settingsWriteFailed", &[("error", error)]);
    let content = to_text(&config).map_err(failed)?;
    fs::copy(path, backup).map_err(|error| failed(error.to_string()))?;
    // Written next to the config and renamed over it, so a crash can't leave half a file.
    let temp = path.with_extension("rankdb-tmp");
    fs::write(&temp, content).and_then(|()| fs::rename(&temp, path)).map_err(|error| {
        let _ = fs::remove_file(&temp);
        failed(error.to_string())
    })
}

pub fn same_email(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

fn load(path: &Path) -> Result<Value, String> {
    let failed = |error: String| crate::text::format("errors.battlenet.settingsReadFailed", &[("error", error)]);
    let content = fs::read(path).map_err(|error| failed(error.to_string()))?;
    serde_json::from_slice(&content).map_err(|error| failed(error.to_string()))
}

fn emails_in(config: &Value) -> Vec<String> {
    let list = config["Client"]["SavedAccountNames"].as_str().unwrap_or_default();
    list.split(',').map(str::trim).filter(|email| !email.is_empty()).map(str::to_owned).collect()
}

/// The launcher's own layout: four spaces, Windows line endings and `/` written as `\/`. A `/` can
/// only be inside a string here, so replacing them all is safe.
fn to_text(config: &Value) -> Result<String, String> {
    let mut out = Vec::new();
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, PrettyFormatter::with_indent(b"    "));
    config.serialize(&mut serializer).map_err(|error| error.to_string())?;
    let content = String::from_utf8(out).map_err(|error| error.to_string())?;
    Ok(content.replace('/', "\\/").replace('\n', "\r\n") + "\r\n")
}

#[cfg(test)]
mod tests {
    use super::super::test_dir::TestDir;
    use super::*;

    const CONFIG: &str = "{\r\n    \"Client\": {\r\n        \"Language\": \"enUS\",\r\n        \"SavedAccountNames\": \"one@a.com,two+1@a.com,two+2@a.com\",\r\n        \"AutoLogin\": \"true\"\r\n    },\r\n    \"Games\": {\r\n        \"prometheus\": {\r\n            \"Path\": \"C:\\/Games\"\r\n        }\r\n    }\r\n}\r\n";

    #[test]
    fn switching_moves_the_email_first_and_changes_nothing_else() {
        let dir = TestDir::new();
        let (path, backup) = (dir.file("c.config"), dir.file("backup"));
        fs::write(&path, CONFIG).unwrap();
        set_current(&path, &backup, "TWO+2@a.com").unwrap();
        let expected = CONFIG.replace("one@a.com,two+1@a.com,two+2@a.com", "TWO+2@a.com,one@a.com,two+1@a.com");
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
        assert_eq!(fs::read_to_string(&backup).unwrap(), CONFIG);
        assert_eq!(current_email(&path).unwrap().as_deref(), Some("TWO+2@a.com"));
    }

    #[test]
    fn an_email_that_dropped_off_the_list_is_put_back() {
        let dir = TestDir::new();
        let path = dir.file("c.config");
        fs::write(&path, r#"{"Games":{}}"#).unwrap();
        assert_eq!(current_email(&path).unwrap(), None);
        set_current(&path, &dir.file("backup"), "new@a.com").unwrap();
        assert_eq!(current_email(&path).unwrap().as_deref(), Some("new@a.com"));
    }

    #[test]
    fn broken_or_missing_configs_and_bad_emails_never_write() {
        let dir = TestDir::new();
        let (path, backup) = (dir.file("c.config"), dir.file("backup"));
        assert!(set_current(&path, &backup, "a@a.com").is_err());
        assert!(!path.exists());
        for (content, email) in [("{ half", "a@a.com"), ("[]", "a@a.com"), (CONFIG, "a@a.com,b@a.com"), (CONFIG, " ")] {
            fs::write(&path, content).unwrap();
            assert!(set_current(&path, &backup, email).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), content);
        }
    }
}
