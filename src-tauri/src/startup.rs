//! "Start with Windows": a task of the Task Scheduler that runs when this user signs in, a moment before
//! Explorer starts. Programs in the Startup folder come up to a minute later. Where no task can be made
//! it is a shortcut in that folder. Nothing is written to the registry.

use std::path::{Path, PathBuf};

use windows::core::{w, Interface, BSTR, HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};
use windows::Win32::System::TaskScheduler::{ITaskFolder, ITaskService, TaskScheduler, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink, SLGP_RAWPATH};

use crate::{store, util};

const ARGS: &str = "--autostart";

fn shortcut_path() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    Some(PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs\Startup\Folder Explorer.lnk"))
}

/// Makes the app start with Windows, or not any more.
pub fn set(enabled: bool) -> Result<(), String> {
    let Some(path) = shortcut_path() else { return Ok(()) };
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // for the installer's checkbox (installer-hooks.nsh), which can't ask for the task
    let mark = store::app_dir().join("starts-with-windows");
    if !enabled {
        let _ = std::fs::remove_file(mark);
        let _ = util::run_sta(remove_task);
        return set_at(&path, false, &exe);
    }
    if !mark.exists() {
        let _ = std::fs::write(mark, "");
    }
    // switched off in Windows' own list of startup apps: that only knows the shortcut, so it stays one
    let task = !off_in_windows() && {
        let exe = exe.to_string_lossy().into_owned();
        matches!(util::run_sta(move || put_task(&exe)), Ok(Ok(())))
    };
    set_at(&path, !task, &exe)
}

/// Windows' Settings ▸ Apps ▸ Startup or the Task Manager turned our shortcut off.
fn off_in_windows() -> bool {
    let (mut data, mut size) = ([0u8; 12], 12u32);
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\StartupFolder"),
            w!("Folder Explorer.lnk"),
            RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    // an odd first byte = off
    read.is_ok() && data[0] & 1 == 1
}

// ---------------------------------------------------------------- the task

fn user_sid() -> Option<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        // TOKEN_USER is followed by the SID it points at
        let (mut buf, mut len) = ([0u64; 32], 0u32);
        let read = GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr() as *mut _), std::mem::size_of_val(&buf) as u32, &mut len);
        let _ = CloseHandle(token);
        read.ok()?;
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text).ok()?;
        let sid = text.to_string().ok();
        let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(text.0 as *mut _)));
        sid
    }
}

/// One per user: all of them share the Task Scheduler's folder.
fn task_name(sid: &str) -> String {
    format!("Folder Explorer-{sid}")
}

fn xml_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The task's definition and what tells it from another one. The Task Scheduler's own defaults wouldn't start
/// it on battery, would end it after three days and would run it at low priority.
fn task_xml(exe: &str, sid: &str) -> (String, String) {
    let dir = Path::new(exe).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let (exe, dir) = (xml_text(exe), xml_text(&dir));
    let body = format!(
        r#"<Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{sid}</UserId></LogonTrigger></Triggers>
<Principals><Principal id="Author"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><AllowHardTerminate>false</AllowHardTerminate><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>4</Priority></Settings>
<Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>{ARGS}</Arguments><WorkingDirectory>{dir}</WorkingDirectory></Exec></Actions>"#
    );
    let version = util::short_hash(&body);
    let info = format!("<RegistrationInfo><Version>{version}</Version><Description>Starts Folder Explorer when you sign in. Turn it off in the app: Settings, Behavior, Start with Windows.</Description></RegistrationInfo>");
    (format!(r#"<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">{info}{body}</Task>"#), version)
}

fn tasks() -> windows::core::Result<ITaskFolder> {
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let none = VARIANT::default();
        service.Connect(&none, &none, &none, &none)?;
        service.GetFolder(&BSTR::from("\\"))
    }
}

/// Written only when it is missing or another one (see `set_at`). One the user disabled in the Task
/// Scheduler stays disabled. Needs STA.
fn put_task(exe: &str) -> Result<(), String> {
    let sid = user_sid().ok_or("no user SID")?;
    let (xml, version) = task_xml(exe, &sid);
    let (folder, name) = (tasks().map_err(|e| e.message())?, BSTR::from(task_name(&sid)));
    unsafe {
        let there = || -> windows::core::Result<String> {
            let mut v = BSTR::new();
            folder.GetTask(&name)?.Definition()?.RegistrationInfo()?.Version(&mut v)?;
            Ok(v.to_string())
        };
        if there().is_ok_and(|v| v == version) {
            return Ok(());
        }
        let off = folder.GetTask(&name).and_then(|t| t.Enabled()).is_ok_and(|e| !e.as_bool());
        let none = VARIANT::default();
        let task = folder.RegisterTask(&name, &BSTR::from(xml), TASK_CREATE_OR_UPDATE.0, &none, &none, TASK_LOGON_INTERACTIVE_TOKEN, &none).map_err(|e| e.message())?;
        if off {
            let _ = task.SetEnabled(false.into());
        }
    }
    Ok(())
}

/// Needs STA.
fn remove_task() {
    if let (Some(sid), Ok(folder)) = (user_sid(), tasks()) {
        unsafe {
            let _ = folder.DeleteTask(&BSTR::from(task_name(&sid)), 0);
        }
    }
}

// ---------------------------------------------------------------- the shortcut

/// Runs on every settings save, so the shortcut is only written when it is missing or points
/// elsewhere: rewriting an autostart entry again and again looks like malware persistence to
/// antivirus behaviour monitoring (Defender flagged the app for it).
fn set_at(path: &Path, enabled: bool, exe: &Path) -> Result<(), String> {
    if !enabled {
        let _ = std::fs::remove_file(path);
        return Ok(());
    }
    let dir = exe.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let exe = exe.to_string_lossy().into_owned();
    let path = path.to_string_lossy().into_owned();
    util::run_sta(move || unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| e.message())?;
        let pf: IPersistFile = link.cast().map_err(|e| e.message())?;
        if pf.Load(&HSTRING::from(path.as_str()), STGM_READ).is_ok() {
            let mut target = [0u16; 1024];
            let mut args = [0u16; 512];
            let same = link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32).is_ok()
                && link.GetArguments(&mut args).is_ok()
                && util::norm_path(&util::wide_to_string(&target)) == util::norm_path(&exe)
                && util::wide_to_string(&args) == ARGS;
            if same {
                return Ok(());
            }
        }
        link.SetPath(&HSTRING::from(exe.as_str())).map_err(|e| e.message())?;
        link.SetArguments(&HSTRING::from(ARGS)).map_err(|e| e.message())?;
        link.SetWorkingDirectory(&HSTRING::from(dir.as_str())).map_err(|e| e.message())?;
        pf.Save(&HSTRING::from(path.as_str()), true).map_err(|e| e.message())
    })?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_task_starts_at_sign_in_and_is_never_ended() {
        let (xml, version) = task_xml(r"C:\A & B\fe.exe", "S-1-5-21-1");
        for part in [
            "<LogonTrigger><Enabled>true</Enabled><UserId>S-1-5-21-1</UserId></LogonTrigger>",
            "<RunLevel>LeastPrivilege</RunLevel>",
            "<DisallowStartIfOnBatteries>false<",
            "<StopIfGoingOnBatteries>false<",
            "<ExecutionTimeLimit>PT0S<",
            "<Priority>4<",
            r"<Command>C:\A &amp; B\fe.exe</Command><Arguments>--autostart</Arguments><WorkingDirectory>C:\A &amp; B</WorkingDirectory>",
        ] {
            assert!(xml.contains(part), "{part} in {xml}");
        }
        assert!(xml.contains(&version));
        // the same exe = the same task: nothing is written again
        assert_eq!(task_xml(r"C:\A & B\fe.exe", "S-1-5-21-1").1, version);
        assert_ne!(task_xml(r"C:\B\fe.exe", "S-1-5-21-1").1, version);
        assert!(user_sid().is_some_and(|s| s.starts_with("S-1-")));
    }

    #[test]
    fn the_shortcut_is_written_once_and_refreshed_when_the_exe_moves() {
        let dir = std::env::temp_dir().join(format!("fe-startup-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lnk = dir.join("Folder Explorer.lnk");
        let exe = std::env::current_exe().unwrap();
        set_at(&lnk, true, &exe).unwrap();
        let first = std::fs::metadata(&lnk).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        set_at(&lnk, true, &exe).unwrap();
        assert_eq!(std::fs::metadata(&lnk).unwrap().modified().unwrap(), first, "unchanged shortcut rewritten");
        let other = dir.join("elsewhere.exe");
        set_at(&lnk, true, &other).unwrap();
        assert_ne!(std::fs::metadata(&lnk).unwrap().modified().unwrap(), first, "moved exe not picked up");
        set_at(&lnk, false, &exe).unwrap();
        assert!(!lnk.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
