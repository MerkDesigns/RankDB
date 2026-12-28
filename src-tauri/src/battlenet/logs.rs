//! What Battle.net's own logs say about signing in. It starts a new log each time it starts.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

const SIGNED_IN: &str = "Logged into Battle.net successfully";
/// A Battle.net that found another one running writes this and ends.
const SECOND_COPY: &str = "another instance of battle.net is running";
/// Until its first word about signing in, a Battle.net this young is about to start on it.
const STARTING: Duration = Duration::from_secs(10);

/// Whether a Battle.net started since then has signed in.
pub fn signed_in_since(logs: &Path, started: SystemTime) -> bool {
    let started = started - Duration::from_secs(1);
    newest_first(logs)
        .into_iter()
        .take_while(|(created, _)| *created >= started)
        .any(|(_, path)| read(&path).contains(SIGNED_IN))
}

/// When the Battle.net that is running now started.
pub fn running_since(logs: &Path) -> Option<SystemTime> {
    let newest = newest_first(logs).into_iter().take(5).find(|(_, path)| !read(path).contains(SECOND_COPY));
    newest.map(|(created, _)| created)
}

/// Whether Battle.net is in the middle of signing in. It sometimes renews the saved login then:
/// closed between getting the new one and finishing, the account has neither (2026-12-28,
/// ERROR_TOKEN_NOT_FOUND on its next start) and needs its password again.
pub fn is_signing_in(logs: &Path) -> bool {
    for (created, path) in newest_first(logs).into_iter().take(5) {
        let log = read(&path);
        if !log.contains(SECOND_COPY) {
            return signing_in(&log).unwrap_or_else(|| created.elapsed().is_ok_and(|age| age < STARTING));
        }
    }
    false
}

/// `None` if the log doesn't mention signing in yet.
fn signing_in(log: &str) -> Option<bool> {
    let (mut busy, mut verifying) = (None, false);
    for line in log.lines() {
        if line.contains(SIGNED_IN) || line.contains("Login failed.") {
            (busy, verifying) = (Some(false), false);
        } else if line.contains("status changed: ReceivedToken") {
            // The login page can come by once more before the answer.
            (busy, verifying) = (Some(true), true);
        } else if line.contains("status changed: RequestingToken") || line.contains("challengeType=token-security-checkpoint") {
            busy = Some(true);
        } else if !verifying && ["Login", "Legal"].iter().any(|page| line.contains(&format!("browser state changed: {page}"))) {
            busy = Some(false);
        }
    }
    busy
}

fn read(path: &Path) -> String {
    fs::read(path).map(|log| String::from_utf8_lossy(&log).into_owned()).unwrap_or_default()
}

fn newest_first(logs: &Path) -> Vec<(SystemTime, PathBuf)> {
    let mut found: Vec<_> = fs::read_dir(logs)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("battle.net-"))
        .filter_map(|entry| Some((entry.metadata().and_then(|m| m.created()).ok()?, entry.path())))
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found
}

#[cfg(test)]
mod tests {
    use super::super::test_dir::TestDir;
    use super::*;

    /// What a log says after each of its lines: `.` nothing yet, `B` signing in, `-` safe to close.
    fn after_each_line(lines: &[&str]) -> String {
        (1..=lines.len()).map(|n| signing_in(&lines[..n].join("\r\n")).map_or('.', |busy| if busy { 'B' } else { '-' })).collect()
    }

    // Lines from real logs, shortened (2026-12-28).
    const START: &str = "[InstallInfo] {Main} Operation status changed: opType=Execute oldStatus=Off newStatus=On";
    const RENEWAL: &str = "[LoginController] {Main} External Challenge URL: https://eu.account.battle.net/login/challenge/x?challengeType=token-security-checkpoint";
    const CHALLENGE: &str = "[UnifiedAuth] {} UAuth: browser state changed: Challenge";
    const REQUESTING: &str = "[UnifiedAuth] {Main} UAuth: status changed: RequestingToken";
    const RECEIVED: &str = "[UnifiedAuth] {Main} UAuth: status changed: ReceivedToken";
    const NONE: &str = "[UnifiedAuth] {Main} UAuth: browser state changed: None";
    const DONE: &str = "[UnifiedAuth] {Main} UAuth: browser state changed: Done";
    const PAGE: &str = "[UnifiedAuth] {} UAuth: browser state changed: LoginCredential";
    const LEGAL: &str = "[UnifiedAuth] {} UAuth: browser state changed: Legal";
    const IN: &str = "[BNLogin] {Main} Logged into Battle.net successfully. |bnet=1:0:0|game=2:0:0";
    const FAILED: &str = "[BNLogin] {Main} Login failed. error=ERROR_TOKEN_NOT_FOUND (49)";

    #[test]
    fn a_renewed_login_is_safe_only_once_signed_in() {
        assert_eq!(after_each_line(&[START, RENEWAL, CHALLENGE, REQUESTING, NONE, RECEIVED, DONE, IN, NONE]), ".BBBBBB--");
        assert_eq!(after_each_line(&[START, IN]), ".-");
    }

    #[test]
    fn the_login_page_is_safe_until_something_is_sent_on_it() {
        assert_eq!(after_each_line(&[START, PAGE, REQUESTING, NONE, PAGE]), ".-BB-");
        // The page shows once more between the password and the answer.
        assert_eq!(after_each_line(&[PAGE, REQUESTING, RECEIVED, DONE, NONE, PAGE, IN]), "-BBBBB-");
        assert_eq!(after_each_line(&[PAGE, REQUESTING, LEGAL]), "-B-");
        assert_eq!(after_each_line(&[START, FAILED, PAGE]), ".--");
    }

    #[test]
    fn looks_at_the_newest_log_and_skips_second_copies() {
        let dir = TestDir::new();
        let logs = dir.file("Logs");
        assert!(!is_signing_in(&logs));
        assert_eq!(running_since(&logs), None);
        fs::create_dir(&logs).unwrap();
        let write = |name: &str, text: &str| {
            std::thread::sleep(Duration::from_millis(20));
            fs::write(logs.join(name), text).unwrap();
        };
        write("battle.net-1.log", IN);
        assert!(!is_signing_in(&logs));
        let since = SystemTime::now() + Duration::from_secs(2);
        assert!(signed_in_since(&logs, SystemTime::now()) && !signed_in_since(&logs, since));
        write("battle.net-2.log", START);
        assert!(is_signing_in(&logs), "just started");
        write("battle.net-3.log", SECOND_COPY);
        assert!(is_signing_in(&logs), "a second copy says nothing about the first");
        let first = fs::metadata(logs.join("battle.net-2.log")).unwrap().created().unwrap();
        assert_eq!(running_since(&logs), Some(first));
        write("libcef-4.log", IN);
        assert!(is_signing_in(&logs));
        write("battle.net-2.log", &[START, PAGE].join("\r\n"));
        assert!(!is_signing_in(&logs));
    }
}
