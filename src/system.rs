//! The Recycle Bin, the hibernation file and the page file.
//!
//! The last two need an administrator. For those, Windows' own powercfg.exe
//! and reg.exe are started through the usual Windows prompt, by full path and
//! with fixed arguments.

use crate::scan::{drive, wide};
use serde::{Deserialize, Serialize};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::{fs, io};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HANDLE, HWND};
use windows_sys::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW;
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::System::ProcessStatus::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId, SW_HIDE, SW_SHOWNORMAL};

const MEMORY_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
const POWER_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Power";
const AUTOMATIC: &str = r"?:\pagefile.sys";
const GB: u64 = 1 << 30;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Status {
    /// The drive Windows is on. The other two files are there.
    pub drive: String,
    pub bin_size: u64,
    pub bin_items: u64,
    pub hibernation: Hibernation,
    pub hibernation_size: u64,
    pub page: Page,
    pub page_size: u64,
    /// The limit Stowaway would set, in GB. 0 when there is nothing to gain.
    pub page_limit: u64,
    pub memory: u64,
}

impl Status {
    /// Why it isn't known what is in the bin.
    pub fn closed_bin(&self) -> Option<&'static str> {
        None
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Hibernation {
    Off,
    Reduced,
    Full,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Page {
    /// Windows picks the size.
    Automatic,
    /// One limit on the Windows drive, which is what Stowaway sets.
    Limited,
    /// Set up by hand in some other way, so left alone.
    Custom,
}

/// Asked from Windows itself, because environment variables can be changed.
pub fn windows_folder() -> String {
    let mut buffer = [0u16; 260];
    let n = unsafe { GetSystemWindowsDirectoryW(buffer.as_mut_ptr(), 260) } as usize;
    String::from_utf16_lossy(&buffer[..n.min(260)])
}

pub fn status() -> Status {
    let letter = windows_folder()[..2].to_string();
    let size = |name: &str| file_size(&letter, name);

    let mut bin = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, i64Size: 0, i64NumItems: 0 };
    unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut bin) };

    let hibernation_size = size("hiberfil.sys");
    let hibernation = match (number(POWER_KEY, "HibernateEnabled"), number(POWER_KEY, "HiberFileType")) {
        (Some(0), _) => Hibernation::Off,
        _ if hibernation_size == 0 => Hibernation::Off,
        (_, Some(1)) => Hibernation::Reduced,
        _ => Hibernation::Full,
    };

    let mut info: PERFORMANCE_INFORMATION = unsafe { std::mem::zeroed() };
    let bytes = size_of::<PERFORMANCE_INFORMATION>() as u32;
    let ok = unsafe { GetPerformanceInfo(&mut info, bytes) } != 0;
    let memory = (info.PhysicalTotal * info.PageSize) as u64;
    let peak = (info.CommitPeak * info.PageSize) as u64;
    let page_size = size("pagefile.sys");
    Status {
        page: page_kind(&page_setting(), &letter),
        page_limit: if ok { page_limit(memory, peak, page_size) } else { 0 },
        bin_size: bin.i64Size.max(0) as u64,
        bin_items: bin.i64NumItems.max(0) as u64,
        drive: letter,
        hibernation,
        hibernation_size,
        page_size,
        memory,
    }
}

/// Takes the most this PC has used since it started, counts only half of its
/// memory towards that, adds half again and never goes under 4 GB, so that a limit doesn't make programs run out of memory.
fn page_limit(memory: u64, peak: u64, now: u64) -> u64 {
    let needed = peak.saturating_sub(memory / 2) * 3 / 2;
    let limit = needed.div_ceil(GB).max(4);
    if (limit + 1) * GB <= now { limit } else { 0 }
}

fn page_kind(setting: &[String], letter: &str) -> Page {
    match setting {
        [one] if one.trim() == AUTOMATIC => Page::Automatic,
        [one] => {
            let parts: Vec<&str> = one.split_whitespace().collect();
            let ours = format!("{letter}\\pagefile.sys");
            match parts[..] {
                [file, "1024", max] if file.eq_ignore_ascii_case(&ours) && max != "0" => Page::Limited,
                _ => Page::Custom,
            }
        }
        _ => Page::Custom,
    }
}

fn file_size(letter: &str, name: &str) -> u64 {
    // These files are always open, so their size comes from the folder listing.
    fs::read_dir(format!("{letter}\\"))
        .into_iter()
        .flatten()
        .flatten()
        .find(|e| e.file_name().eq_ignore_ascii_case(name))
        .and_then(|e| e.metadata().ok())
        .map_or(0, |m| m.len())
}

fn number(key: &str, name: &str) -> Option<u32> {
    number_in(HKEY_LOCAL_MACHINE, key, name)
}

fn number_in(hive: HKEY, key: &str, name: &str) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4u32);
    let result = unsafe {
        RegGetValueW(
            hive,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut value as *mut u32 as _,
            &mut size,
        )
    };
    (result == 0).then_some(value)
}

fn page_setting() -> Vec<String> {
    let mut buffer = [0u16; 2048];
    let mut size = size_of_val(&buffer) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(MEMORY_KEY).as_ptr(),
            wide("PagingFiles").as_ptr(),
            RRF_RT_REG_MULTI_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr() as _,
            &mut size,
        )
    };
    if result != 0 {
        return vec![];
    }
    String::from_utf16_lossy(&buffer[..size as usize / 2])
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

/// How much the Recycle Bin of a drive has room for. Whatever is larger Windows
/// deletes for good without a word, so this has to be known beforehand.
pub fn bin_room(letter: &str) -> u64 {
    const POLICIES: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
    const BINS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume";
    let banned = |hive| number_in(hive, POLICIES, "NoRecycleFiles") == Some(1);
    if banned(HKEY_CURRENT_USER) || banned(HKEY_LOCAL_MACHINE) {
        return 0;
    }
    let mut name = [0u16; 64];
    let root = wide(&format!("{letter}\\"));
    if unsafe { GetVolumeNameForVolumeMountPointW(root.as_ptr(), name.as_mut_ptr(), 64) } == 0 {
        return 0;
    }
    let name = String::from_utf16_lossy(&name);
    let Some(volume) = name.find('{').zip(name.find('}')).map(|(a, b)| &name[a..=b]) else { return 0 };
    let key = format!("{BINS}\\{volume}");
    if number_in(HKEY_CURRENT_USER, &key, "NukeOnDelete") == Some(1) {
        return 0;
    }
    match number_in(HKEY_CURRENT_USER, &key, "MaxCapacity") {
        Some(megabytes) => (megabytes as u64) << 20,
        // Never used so far. What Windows will allow it is at least this much,
        // and drives that get pulled out have none.
        None => drive(letter).filter(|d| d.fixed).map_or(0, |d| d.total / 25),
    }
}

/// Windows shows its own "are you sure" box first.
pub fn empty_bin(window: isize) -> Result<(), String> {
    let result = unsafe { SHEmptyRecycleBinW(window as HWND, std::ptr::null(), 0) };
    // Windows also reports an error for "No" and for a bin that is empty.
    if result == 0 { Ok(()) } else { Err("The Recycle Bin was not emptied.".into()) }
}

pub fn set_hibernation(to: Hibernation) -> Result<(), String> {
    let arguments = match (to, status().hibernation) {
        (Hibernation::Off, _) => "/hibernate off",
        (Hibernation::Reduced, _) => "/hibernate /type reduced",
        (Hibernation::Full, Hibernation::Off) => "/hibernate on",
        (Hibernation::Full, _) => "/hibernate /type full",
    };
    as_administrator("powercfg.exe", arguments)?;
    if status().hibernation == to || to == Hibernation::Full {
        Ok(())
    } else {
        Err("Windows kept the hibernation file as it was.".into())
    }
}

/// Takes effect after a restart. `limit` puts a ceiling on it, else automatic.
pub fn set_page_file(limit: bool) -> Result<(), String> {
    let now = status();
    if now.page == Page::Custom {
        return Err("The page file was set up by hand, so Stowaway leaves it alone.".into());
    }
    let value = match (limit, now.page_limit) {
        (false, _) => AUTOMATIC.to_string(),
        (true, 0) => return Err("The page file is already about as small as it should be.".into()),
        (true, gb) => format!("{}\\pagefile.sys 1024 {}", now.drive, gb * 1024),
    };
    as_administrator(
        "reg.exe",
        &format!(r#"add "HKLM\{MEMORY_KEY}" /v PagingFiles /t REG_MULTI_SZ /d "{value}" /f"#),
    )?;
    if page_setting() == [value] { Ok(()) } else { Err("Windows did not save the change.".into()) }
}

/// A program that was started from here.
pub struct Started(OwnedHandle);

impl Started {
    /// Waits this many milliseconds for it to end, and gives its answer.
    pub fn ended(&self, wait: u32) -> Option<u32> {
        let mut code = 1u32;
        unsafe {
            let program = self.0.as_raw_handle() as HANDLE;
            if WaitForSingleObject(program, wait) != 0 {
                return None;
            }
            GetExitCodeProcess(program, &mut code);
        }
        Some(code)
    }
}

/// Starts a program by its full path, after the Windows administrator prompt
/// if `ask`.
pub fn start(program: &str, arguments: &str, ask: bool) -> io::Result<Started> {
    launch(program, arguments, if ask { "runas" } else { "open" }, SW_SHOWNORMAL)
}

/// What to say when something couldn't be started. Saying no to Windows is
/// not the same as Windows not managing it.
pub fn why(what: &str, e: &io::Error) -> String {
    match e.raw_os_error() {
        Some(code) if code == ERROR_CANCELLED as i32 => format!("{what}, because Windows wasn't given permission."),
        _ => format!("{what}, because Windows couldn't start it. {e}"),
    }
}

pub fn launch(program: &str, arguments: &str, verb: &str, show: i32) -> io::Result<Started> {
    let (verb, file, arguments) = (wide(verb), wide(program), wide(arguments));
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = arguments.as_ptr();
    info.nShow = show;
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if info.hProcess.is_null() {
        return Err(io::Error::other("Nothing was started."));
    }
    Ok(Started(unsafe { OwnedHandle::from_raw_handle(info.hProcess as _) }))
}

/// Runs a program from System32 after the Windows administrator prompt.
fn as_administrator(program: &str, arguments: &str) -> Result<(), String> {
    let program = format!("{}\\System32\\{program}", windows_folder());
    let started = launch(&program, arguments, "runas", SW_HIDE)
        .map_err(|e| why("Nothing was changed", &e))?;
    if started.ended(60_000) == Some(0) { Ok(()) } else { Err("Windows refused the change.".into()) }
}

/// Tells a copy started by `step_down` not to try that again.
pub const AGAIN: &str = "--asked";

/// Opens this program again with the rights that the desktop has, which are
/// the person's ordinary ones.
pub fn step_down() -> io::Result<()> {
    let done = |ok: i32| if ok != 0 { Ok(()) } else { Err(io::Error::last_os_error()) };
    let me = std::env::current_exe()?;
    unsafe {
        let mut id = 0;
        GetWindowThreadProcessId(GetShellWindow(), &mut id);
        if id == 0 {
            return Err(io::Error::other("There is no desktop."));
        }
        let desktop = OpenProcess(PROCESS_CREATE_PROCESS, 0, id);
        done((!desktop.is_null()) as i32)?;
        let desktop = OwnedHandle::from_raw_handle(desktop as _);
        let parent = desktop.as_raw_handle() as HANDLE;
        // A program gets its rights from the one it says it was started by.
        let mut room = [0u64; 16];
        let mut size = size_of_val(&room);
        let list = room.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
        done(InitializeProcThreadAttributeList(list, 1, 0, &mut size))?;
        let by = PROC_THREAD_ATTRIBUTE_PARENT_PROCESS as usize;
        done(UpdateProcThreadAttribute(list, 0, by, &parent as *const HANDLE as _, size_of::<HANDLE>(), std::ptr::null_mut(), std::ptr::null()))?;
        let mut how: STARTUPINFOEXW = std::mem::zeroed();
        how.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        how.lpAttributeList = list;
        let (program, mut line) = (wide(&me.to_string_lossy()), wide(&format!("\"{}\" {AGAIN}", me.display())));
        let mut new: PROCESS_INFORMATION = std::mem::zeroed();
        done(CreateProcessW(
            program.as_ptr(),
            line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT,
            std::ptr::null(),
            std::ptr::null(),
            &how.StartupInfo,
            &mut new,
        ))?;
        CloseHandle(new.hThread);
        CloseHandle(new.hProcess);
    }
    Ok(())
}

/// Opens a file or folder the way a double-click would. By what it is and not
/// by its name: Windows takes a folder `a` for `a.exe` beside it otherwise.
pub fn open(path: &str) {
    let name = wide(path);
    let mut item = std::ptr::null_mut();
    unsafe {
        CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
        if SHParseDisplayName(name.as_ptr(), std::ptr::null_mut(), &mut item, 0, std::ptr::null_mut()) == 0 {
            let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
            info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
            info.fMask = SEE_MASK_IDLIST | SEE_MASK_NOASYNC;
            info.lpIDList = item as _;
            info.nShow = SW_SHOWNORMAL;
            ShellExecuteExW(&mut info);
            CoTaskMemFree(item as _);
        }
        CoUninitialize();
    }
}

/// A text that was put in the registry for everybody on this PC.
pub fn words(key: &str, name: &str) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut size = size_of_val(&buffer) as u32;
    let result = unsafe {
        let (key, name) = (wide(key), wide(name));
        RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buffer.as_mut_ptr() as _, &mut size)
    };
    let text = String::from_utf16_lossy(buffer.get(..size as usize / 2)?).trim_end_matches('\0').to_string();
    (result == 0 && !text.is_empty()).then_some(text)
}

/// Free space on the Windows drive.
pub fn free() -> u64 {
    drive(&windows_folder()[..2]).map_or(0, |d| d.free)
}

/// Gives Windows back memory that isn't needed any more. Otherwise much of what
/// a scan took stays set aside for the next one.
pub fn give_back() {
    use windows_sys::Win32::System::Memory::*;
    use windows_sys::Win32::System::SystemServices::*;
    let how = HEAP_OPTIMIZE_RESOURCES_INFORMATION { Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, Flags: 0 };
    unsafe {
        HeapSetInformation(std::ptr::null_mut(), HeapOptimizeResources, &raw const how as _, size_of_val(&how));
        HeapCompact(GetProcessHeap(), 0);
    }
}

/// Shows something in its folder.
pub fn show(path: &str) {
    // Windows doesn't allow quotes in names, so this can't be broken out of.
    if path.contains('"') {
        return;
    }
    let explorer = format!("{}\\explorer.exe", windows_folder());
    let _ = std::process::Command::new(explorer).raw_arg(format!("/select,\"{path}\"")).spawn();
}

/// The day, month and year of a time, by the clock of this PC.
pub fn day_of(time: u64) -> Option<(u32, u32, u32)> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    // Windows counts tenths of microseconds since 1601.
    let ticks = time.saturating_add(11_644_473_600).saturating_mul(10_000_000);
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut there: SYSTEMTIME = unsafe { std::mem::zeroed() };
    let mut here = there;
    let known = unsafe { FileTimeToSystemTime(&file, &mut there) != 0 && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &there, &mut here) != 0 };
    known.then_some((here.wDay as u32, here.wMonth as u32, here.wYear as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_limit_is_generous() {
        // 16 GB of memory, 14 GB used at most, 12 GB file: 9 GB is plenty.
        assert_eq!(page_limit(16 * GB, 14 * GB, 12 * GB), 9);
        // Hardly used, so the smallest limit.
        assert_eq!(page_limit(32 * GB, 10 * GB, 12 * GB), 4);
        // Nothing worth gaining.
        assert_eq!(page_limit(32 * GB, 10 * GB, 4 * GB), 0);
        assert_eq!(page_limit(8 * GB, 30 * GB, 20 * GB), 0);
    }

    #[test]
    fn only_simple_page_files_are_touched() {
        let kind = |s: &[&str]| page_kind(&s.iter().map(|s| s.to_string()).collect::<Vec<_>>(), "C:");
        assert_eq!(kind(&[AUTOMATIC]), Page::Automatic);
        assert_eq!(kind(&[r"c:\pagefile.sys 1024 4096"]), Page::Limited);
        assert_eq!(kind(&[r"C:\pagefile.sys 0 0"]), Page::Custom);
        assert_eq!(kind(&[r"D:\pagefile.sys 1024 4096"]), Page::Custom);
        assert_eq!(kind(&[r"C:\pagefile.sys 1024 4096", r"D:\pagefile.sys 0 0"]), Page::Custom);
        assert_eq!(kind(&[]), Page::Custom);
    }

    #[test]
    fn status_reads_this_pc() {
        let s = status();
        assert!(s.memory > GB && s.drive.ends_with(':') && free() > 0, "{s:?}");
    }
}
