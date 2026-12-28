//! Finding, closing and starting the Battle.net launcher.

use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant, SystemTime},
};
use windows::{
    core::w,
    Win32::{
        Foundation::{CloseHandle, ERROR_SUCCESS},
        System::{
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS},
            Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ},
            Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE},
        },
    },
};

use super::{
    login::{self, Options, Password, SignIn},
    logs::{is_signing_in, running_since, signed_in_since},
    page::BattleNetPage,
};
const EXE: &str = "Battle.net.exe";
const CLOSE_TIMEOUT: Duration = Duration::from_secs(8);
/// Signing in takes about 5 seconds; one that hangs isn't waited for longer than this.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(12);

pub trait Launcher: Send + Sync {
    /// Returns once closing the launcher can't cost it a saved login (`logs::is_signing_in`).
    fn wait_until_safe(&self);
    /// Returns once no launcher process is left.
    fn close(&self) -> Result<(), String>;
    /// Starts the launcher, or brings it up if it's already running.
    fn start(&self) -> Result<Started, String>;
    /// Waits for `email` to be signed in. `password` is only asked for when Battle.net wants it.
    fn sign_in(
        &self,
        started: Started,
        email: &str,
        fill_in: bool,
        password: &dyn Fn() -> Result<Option<Password>, String>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<SignIn, String>;
    fn signed_in_since(&self, started: Started) -> bool;
}

#[derive(Clone, Copy)]
pub struct Started {
    pub at: SystemTime,
    /// False if it was already running.
    pub fresh: bool,
}

pub struct BattleNet {
    pub logs: PathBuf,
}

impl Launcher for BattleNet {
    fn wait_until_safe(&self) {
        let deadline = Instant::now() + SIGN_IN_TIMEOUT;
        let mut waited = false;
        while !process_ids(EXE).is_empty() && is_signing_in(&self.logs) && Instant::now() < deadline {
            waited = true;
            sleep(Duration::from_millis(150));
        }
        if waited {
            // Its last word comes a moment before it's done.
            sleep(Duration::from_millis(500));
        }
    }

    fn close(&self) -> Result<(), String> {
        // Closing its window only hides it in the tray, so the processes are ended.
        let deadline = Instant::now() + CLOSE_TIMEOUT;
        loop {
            let running = process_ids(EXE);
            if running.is_empty() {
                return Ok(());
            }
            if Instant::now() > deadline {
                return Err(crate::text::text("errors.battlenet.wontClose").into());
            }
            running.into_iter().for_each(terminate);
            sleep(Duration::from_millis(100));
        }
    }

    fn start(&self) -> Result<Started, String> {
        let fresh = process_ids(EXE).is_empty();
        // One that's already running writes its sign-in to the log it started with.
        let running = if fresh { None } else { running_since(&self.logs) };
        let started = Started { at: running.unwrap_or_else(SystemTime::now), fresh };
        let exe = find_exe().ok_or_else(|| crate::text::text("errors.battlenet.notInstalled").to_string())?;
        let mut command = Command::new(&exe);
        if let Some(folder) = exe.parent() {
            command.current_dir(folder);
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| crate::text::format("errors.battlenet.startFailed", &[("error", error.to_string())]))?;
        Ok(started)
    }

    fn sign_in(
        &self,
        started: Started,
        email: &str,
        fill_in: bool,
        password: &dyn Fn() -> Result<Option<Password>, String>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<SignIn, String> {
        let mut page = BattleNetPage::new(|| process_ids(EXE), self.logs.clone(), started.at)?;
        let options = Options { fill_in, fresh: started.fresh, tick: Duration::from_millis(250) };
        login::sign_in(&mut page, email, password, cancelled, options)
    }

    fn signed_in_since(&self, started: Started) -> bool {
        signed_in_since(&self.logs, started.at)
    }
}

pub fn is_installed() -> bool {
    find_exe().is_some()
}

fn find_exe() -> Option<PathBuf> {
    let default = std::env::var_os("ProgramFiles(x86)").map(|p| PathBuf::from(p).join("Battle.net"));
    [install_location(), default].into_iter().flatten().map(|folder| folder.join(EXE)).find(|exe| exe.is_file())
}

fn install_location() -> Option<PathBuf> {
    let mut buffer = [0u16; 1024];
    let mut bytes = size_of_val(&buffer) as u32;
    // SAFETY: `bytes` is the buffer's size; the call writes at most that much.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Battle.net"),
            w!("InstallLocation"),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    (status == ERROR_SUCCESS).then(|| PathBuf::from(wide_to_os(&buffer)))
}

/// Empty as well when Windows can't list the processes; ending or starting one then fails by itself.
fn process_ids(exe: &str) -> Vec<u32> {
    let mut ids = Vec::new();
    // SAFETY: the snapshot is checked and closed, and `dwSize` is set as the API requires.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return ids };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            if wide_to_os(&entry.szExeFile).eq_ignore_ascii_case(exe) {
                ids.push(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    ids
}

/// Failures are left to `close`, which looks again and times out.
fn terminate(id: u32) {
    // SAFETY: the handle is ours and closed after.
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_TERMINATE, false, id) {
            let _ = TerminateProcess(process, 0);
            let _ = CloseHandle(process);
        }
    }
}

fn wide_to_os(text: &[u16]) -> OsString {
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    OsString::from_wide(&text[..end])
}

#[cfg(test)]
mod tests {
    use super::super::test_dir::TestDir;
    use super::*;

    #[test]
    fn finds_and_ends_a_process_by_name() {
        // A copy with its own name, so nothing else can match.
        let dir = TestDir::new();
        let exe = dir.file("rankdb-test-victim.exe");
        std::fs::copy(r"C:\Windows\System32\PING.EXE", &exe).unwrap();
        let mut child = Command::new(&exe).args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap();
        let ids = process_ids("RankDB-test-victim.exe");
        ids.iter().copied().for_each(terminate);
        child.wait().unwrap();
        assert_eq!(ids, [child.id()]);
        // Windows can list an ended process a moment longer; `close` looks again as well.
        let deadline = Instant::now() + CLOSE_TIMEOUT;
        while !process_ids("rankdb-test-victim.exe").is_empty() {
            assert!(Instant::now() < deadline, "still listed");
            sleep(Duration::from_millis(20));
        }
    }
}
