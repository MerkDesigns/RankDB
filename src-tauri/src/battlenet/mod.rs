//! Switching the account Battle.net is signed in to (docs/ARCHITECTURE.md, "Account switching").
//!
//! A switch ends Battle.net, puts the account's email first in its config and starts it again,
//! which takes a fraction of a second. It's never ended in the middle of signing in (`logs.rs`): that
//! can cost an account its saved login. Battle.net then signs in with the login it remembers. If it
//! shows its login page instead, `login.rs` makes sure it's for the right account and can fill it in. That part waits for Battle.net, so it
//! runs in the background, and any newer switch cancels it.
//!
//! Emails and passwords stay in Rust: the page only names accounts by ID.

use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, PoisonError,
    },
    thread::sleep,
    time::Duration,
};
use tauri::{AppHandle, Manager, State};

mod config;
mod launcher;
mod login;
mod logs;
mod page;

use launcher::{BattleNet, Launcher, Started};
pub use login::{Password, SignIn};

use crate::db::Database;

/// One click on a switch button. Only the latest one counts.
#[derive(Clone, Copy, PartialEq)]
struct Turn(u64);

#[derive(Clone)]
struct Job {
    turn: Turn,
    account_id: i64,
    email: String,
    started: Option<Started>,
}

/// How long a start of ours can still be signing in.
const SIGNING_IN: Duration = Duration::from_secs(60);
/// How long to look out for the user finishing the login by hand.
const BY_HAND: Duration = Duration::from_secs(15 * 60);

pub struct Switcher {
    config: PathBuf,
    launcher: Box<dyn Launcher>,
    latest: AtomicU64,
    job: Mutex<Option<Job>>,
    /// Held while Battle.net is restarted, with the last time that was done.
    restart: Mutex<Option<Started>>,
}

impl Switcher {
    /// `None` without the folders Battle.net keeps its files in.
    pub fn real() -> Option<Self> {
        let folder = |name| std::env::var_os(name).map(|path| PathBuf::from(path).join("Battle.net"));
        let logs = folder("LOCALAPPDATA")?.join("Logs");
        Some(Self::new(folder("APPDATA")?.join("Battle.net.config"), Box::new(BattleNet { logs })))
    }

    fn new(config: PathBuf, launcher: Box<dyn Launcher>) -> Self {
        Self { config, launcher, latest: AtomicU64::new(0), job: Mutex::new(None), restart: Mutex::new(None) }
    }

    /// Whether Battle.net signs in to this email. Asked for every account, so the config is read once.
    pub fn is_current(&self) -> Result<impl Fn(&str) -> bool, String> {
        let current = config::current_email(&self.config)?;
        Ok(move |email: &str| current.as_deref().is_some_and(|current| config::same_email(current, email)))
    }

    /// Notes down the next switch and cancels whatever is still running.
    pub fn prepare(&self, account_id: i64, email: String) -> u64 {
        let turn = Turn(self.latest.fetch_add(1, Ordering::SeqCst) + 1);
        *self.job.lock().unwrap_or_else(PoisonError::into_inner) = Some(Job { turn, account_id, email, started: None });
        turn.0
    }

    fn is_latest(&self, turn: Turn) -> bool {
        self.latest.load(Ordering::SeqCst) == turn.0
    }

    fn job(&self, turn: Turn) -> Option<Job> {
        let job = self.job.lock().unwrap_or_else(PoisonError::into_inner);
        job.clone().filter(|job| job.turn == turn && self.is_latest(turn))
    }

    /// Makes the job's account the current one. If it already is, Battle.net only comes up.
    /// False if a newer switch came first.
    fn run(&self, turn: Turn) -> Result<bool, String> {
        let mut last = self.restart.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(job) = self.job(turn) else { return Ok(false) };
        let started = if self.is_current()?(&job.email) {
            let started = self.launcher.start()?;
            // Picked again while it's still signing in: carry on with that start.
            let recent = last.filter(|last| last.at.elapsed().is_ok_and(|age| age < SIGNING_IN));
            if started.fresh { started } else { recent.unwrap_or(started) }
        } else {
            // Battle.net rewrites its config while it runs. It's started again even if the change
            // fails, so an error never leaves the user without it.
            self.launcher.wait_until_safe();
            // Clicks made meanwhile skip this one.
            if !self.is_latest(turn) {
                return Ok(false);
            }
            self.launcher.close()?;
            let changed = config::set_current(&self.config, &self.config.with_extension("config.rankdb-backup"), &job.email);
            let started = self.launcher.start();
            changed?;
            let started = started?;
            *last = Some(started);
            started
        };
        if let Some(job) = self.job.lock().unwrap_or_else(PoisonError::into_inner).as_mut().filter(|job| job.turn == turn) {
            job.started = Some(started);
        }
        Ok(true)
    }

    /// Waits for the sign-in that `run` started, and fills in the login page if that's wanted.
    fn finish(&self, turn: Turn, fill_in: bool, password: &dyn Fn(i64) -> Result<Option<Password>, String>) -> Result<SignIn, String> {
        let Some(Job { account_id, email, started: Some(started), .. }) = self.job(turn) else {
            return Ok(SignIn::Cancelled);
        };
        let result = self.launcher.sign_in(started, &email, fill_in, &|| password(account_id), &|| !self.is_latest(turn));
        // Whatever it saw last may have been the next account's.
        if self.is_latest(turn) { result } else { Ok(SignIn::Cancelled) }
    }

    /// Waits for the user to finish the login themselves.
    fn wait_by_hand(&self, turn: Turn, tick: Duration, limit: Duration) -> bool {
        let deadline = std::time::Instant::now() + limit;
        while std::time::Instant::now() < deadline {
            let Some(Job { started: Some(started), .. }) = self.job(turn) else { return false };
            if self.launcher.signed_in_since(started) {
                return true;
            }
            sleep(tick);
        }
        false
    }
}

/* ---------- Commands (the ones that read accounts are in db/switching.rs) ---------- */

/// Whether to offer switching at all. Not in the Microsoft Store build yet: Windows may redirect
/// what a packaged app writes under AppData, and Battle.net would never see the change.
#[tauri::command]
pub fn switching_available(app: AppHandle) -> bool {
    !cfg!(feature = "store") && app.try_state::<Arc<Switcher>>().is_some() && launcher::is_installed()
}

/// Off the async workers: these wait for Battle.net.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|error| error.to_string())?
}

/// Runs the switch `prepare_switch` returned. False if a newer one came first.
#[tauri::command]
pub async fn run_switch(switcher: State<'_, Arc<Switcher>>, turn: u64) -> Result<bool, String> {
    let switcher = Arc::clone(&switcher);
    blocking(move || switcher.run(Turn(turn))).await
}

/// Resolves once Battle.net has signed in or needs the user. The password is read only when
/// Battle.net asks for one, and only with `fill_in`.
#[tauri::command]
pub async fn finish_switch(app: AppHandle, switcher: State<'_, Arc<Switcher>>, turn: u64, fill_in: bool) -> Result<SignIn, String> {
    let switcher = Arc::clone(&switcher);
    blocking(move || switcher.finish(Turn(turn), fill_in, &|account_id| app.state::<Database>().password_for_login(account_id))).await
}

/// After `finish_switch` left the login to the user: true once they've signed in.
#[tauri::command]
pub async fn wait_for_login(switcher: State<'_, Arc<Switcher>>, turn: u64) -> Result<bool, String> {
    let switcher = Arc::clone(&switcher);
    blocking(move || Ok(switcher.wait_by_hand(Turn(turn), Duration::from_secs(2), BY_HAND))).await
}

#[cfg(test)]
mod test_dir {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A folder of its own, removed again afterwards.
    pub struct TestDir(PathBuf);

    impl TestDir {
        pub fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!("rankdb-battlenet-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
            let path = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        pub fn file(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{test_dir::TestDir, *};
    use std::{fs, sync::atomic::AtomicBool, time::SystemTime};

    type Log = Arc<Mutex<Vec<String>>>;

    /// Writes down what it was asked to do.
    struct Recorder {
        config: PathBuf,
        log: Log,
        running: AtomicBool,
        signing_in: Duration,
    }

    impl Launcher for Recorder {
        fn wait_until_safe(&self) {
            self.log.lock().unwrap().push("wait".into());
            sleep(self.signing_in);
        }
        fn close(&self) -> Result<(), String> {
            self.log.lock().unwrap().push("close".into());
            self.running.store(false, Ordering::SeqCst);
            Ok(())
        }
        fn start(&self) -> Result<Started, String> {
            let current = config::current_email(&self.config).unwrap().unwrap_or_default();
            self.log.lock().unwrap().push(format!("start {current}"));
            Ok(Started { at: SystemTime::now(), fresh: !self.running.swap(true, Ordering::SeqCst) })
        }
        fn sign_in(
            &self,
            _: Started,
            email: &str,
            fill_in: bool,
            password: &dyn Fn() -> Result<Option<Password>, String>,
            _: &dyn Fn() -> bool,
        ) -> Result<SignIn, String> {
            if !fill_in {
                return Ok(SignIn::NeedsLogin);
            }
            let Some(password) = password()? else { return Ok(SignIn::NeedsPassword) };
            self.log.lock().unwrap().push(format!("sign in {email} {}", *password));
            Ok(SignIn::Done)
        }
        fn signed_in_since(&self, _: Started) -> bool {
            true
        }
    }

    fn switcher(dir: &TestDir) -> (Switcher, Log) {
        switcher_signing_in(dir, Duration::ZERO)
    }

    fn switcher_signing_in(dir: &TestDir, signing_in: Duration) -> (Switcher, Log) {
        let config = dir.file("Battle.net.config");
        fs::write(&config, r#"{"Client":{"SavedAccountNames":"a@x,b@x"}}"#).unwrap();
        let log = Log::default();
        let recorder = Recorder { config: config.clone(), log: Arc::clone(&log), running: AtomicBool::new(true), signing_in };
        (Switcher::new(config, Box::new(recorder)), log)
    }

    fn password(account_id: i64) -> Result<Option<Password>, String> {
        Ok((account_id == 2).then(|| Password::new("pw-two".into())))
    }

    #[test]
    fn switching_edits_between_close_and_start_and_signs_in_with_the_right_password() {
        let dir = TestDir::new();
        let (switcher, log) = switcher(&dir);
        let turn = Turn(switcher.prepare(2, "b@x".into()));
        assert!(switcher.run(turn).unwrap());
        assert_eq!(switcher.finish(turn, true, &password), Ok(SignIn::Done));
        assert_eq!(*log.lock().unwrap(), ["wait", "close", "start b@x", "sign in b@x pw-two"]);
        assert_eq!(switcher.finish(turn, false, &password), Ok(SignIn::NeedsLogin));
        assert!(switcher.wait_by_hand(turn, Duration::ZERO, Duration::from_secs(1)));
        assert!(switcher.is_current().unwrap()("B@x"));
    }

    #[test]
    fn the_current_account_only_brings_battle_net_up() {
        let dir = TestDir::new();
        let (switcher, log) = switcher(&dir);
        let turn = Turn(switcher.prepare(1, "A@x".into()));
        assert!(switcher.run(turn).unwrap());
        assert_eq!(*log.lock().unwrap(), ["start a@x"]);
        assert_eq!(switcher.finish(turn, true, &password), Ok(SignIn::NeedsPassword));
    }

    #[test]
    fn only_the_latest_click_counts() {
        let dir = TestDir::new();
        let (switcher, log) = switcher(&dir);
        let old = Turn(switcher.prepare(1, "a@x".into()));
        let new = Turn(switcher.prepare(2, "b@x".into()));
        assert!(!switcher.run(old).unwrap());
        assert!(log.lock().unwrap().is_empty());
        assert!(switcher.run(new).unwrap());
        switcher.prepare(1, "a@x".into());
        assert_eq!(switcher.finish(new, true, &password), Ok(SignIn::Cancelled));
        assert!(!switcher.wait_by_hand(new, Duration::ZERO, Duration::from_secs(1)));
        assert_eq!(*log.lock().unwrap(), ["wait", "close", "start b@x"]);
    }

    #[test]
    fn a_click_while_battle_net_signs_in_replaces_the_one_waiting() {
        let dir = TestDir::new();
        let (switcher, log) = switcher_signing_in(&dir, Duration::from_millis(200));
        let first = Turn(switcher.prepare(2, "b@x".into()));
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| switcher.run(first).unwrap());
            sleep(Duration::from_millis(50));
            let second = Turn(switcher.prepare(3, "c@x".into()));
            assert!(switcher.run(second).unwrap());
            assert!(!waiting.join().unwrap());
        });
        assert_eq!(*log.lock().unwrap(), ["wait", "wait", "close", "start c@x"]);
    }

    #[test]
    fn picking_an_account_again_carries_on_with_its_sign_in() {
        let dir = TestDir::new();
        let (switcher, _) = switcher(&dir);
        let first = Turn(switcher.prepare(2, "b@x".into()));
        switcher.run(first).unwrap();
        let started = switcher.job(first).unwrap().started.unwrap();
        let again = Turn(switcher.prepare(2, "b@x".into()));
        switcher.run(again).unwrap();
        let carried_on = switcher.job(again).unwrap().started.unwrap();
        assert!(carried_on.fresh && carried_on.at == started.at);
    }

    #[test]
    fn a_failed_change_still_starts_battle_net_and_reports_the_error() {
        let dir = TestDir::new();
        let (switcher, log) = switcher(&dir);
        fs::create_dir(dir.file("Battle.net.config.rankdb-backup")).unwrap();
        let turn = Turn(switcher.prepare(2, "b@x".into()));
        assert!(switcher.run(turn).is_err());
        assert_eq!(*log.lock().unwrap(), ["wait", "close", "start a@x"]);
    }
}
