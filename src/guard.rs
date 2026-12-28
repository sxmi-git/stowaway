//! Keeps other programs from misusing what Stowaway is allowed to do.
//!
//! That matters most when it runs as an administrator. Then any program of
//! the same person, which has fewer rights, could try to have it write to or
//! delete the wrong place, by swapping a folder for a link at the right moment.
//! So here places are opened and held, checked to be the real ones, and
//! worked in by handle. What only administrators may touch is kept where only
//! they can, and everything in the person's own folders is done with no more
//! than that person's ordinary rights.

use crate::scan::wide;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authorization::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;
use windows_sys::Win32::System::Pipes::*;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::*;

const ANYBODY: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
/// Nobody can rename or replace what is open like this.
pub const HELD: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE;

fn done(ok: windows_sys::core::BOOL) -> io::Result<()> {
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn code(result: u32) -> io::Result<()> {
    if result == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(result as i32)) }
}

fn status(result: NTSTATUS) -> io::Result<()> {
    if result >= 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(result) } as i32)) }
}

/// Where Windows says one of its own folders is, wherever that was moved to.
/// Asked from Windows, because anybody can change an environment variable.
pub fn known(folder: &windows_sys::core::GUID) -> Option<String> {
    let mut text = null_mut();
    let result = unsafe { SHGetKnownFolderPath(folder, KF_FLAG_DONT_VERIFY as _, null_mut(), &mut text) };
    let path = (result == 0 && !text.is_null()).then(|| unsafe { read_text(text) });
    unsafe { CoTaskMemFree(text as _) };
    path.map(|p| p.trim_end_matches('\\').to_string()).filter(|p| p.len() > 3)
}

/// Safety: `text` has to end in 0.
unsafe fn read_text(text: *const u16) -> String {
    let length = (0..).take_while(|i| unsafe { *text.add(*i) } != 0).count();
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) })
}

/// Reads one of the program's own files, unless it is larger than it could
/// ever have been made.
pub fn read(path: &Path, most: u64) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let length = file.metadata()?.len();
    let mut bytes = Vec::with_capacity(length.min(most) as usize);
    file.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 <= most { Ok(bytes) } else { Err(io::ErrorKind::FileTooLarge.into()) }
}

// ---- Opening the real thing --------------------------------------------------

/// Opens the real thing at a path: not what a link there points to, and not
/// something else that a link on the way would lead to.
pub fn open_shared(path: &Path, access: u32, share: u32) -> io::Result<File> {
    let file = fs::OpenOptions::new()
        .access_mode(access | SYNCHRONIZE | FILE_READ_ATTRIBUTES)
        .share_mode(share)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    if real_path(&file)?.to_lowercase() != path.to_string_lossy().to_lowercase() {
        return Err(io::Error::other("it is not where it was"));
    }
    Ok(file)
}

pub fn open(path: &Path, access: u32) -> io::Result<File> {
    open_shared(path, access, HELD)
}

/// Where an open file is, with no links left in the path.
pub fn real_path(file: &File) -> io::Result<String> {
    let mut name = [0u16; 1024];
    let mut long = vec![];
    let ask = |name: &mut [u16]| unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle() as _, name.as_mut_ptr(), name.len() as u32, 0) as usize
    };
    let mut length = ask(&mut name);
    let mut name = &mut name[..];
    if length >= name.len() {
        long.resize(length + 1, 0);
        name = &mut long;
        length = ask(name);
    }
    match name.get(..length) {
        Some(name) if length > 0 => Ok(String::from_utf16_lossy(name)),
        _ => Err(io::Error::last_os_error()),
    }
}

/// The same for a folder that may not be a link itself.
pub fn open_folder(path: &Path) -> io::Result<File> {
    not_a_link(open(path, FILE_LIST_DIRECTORY)?)
}

pub fn not_a_link(file: File) -> io::Result<File> {
    if file.metadata()?.file_type().is_symlink() { Err(io::Error::other("it is not where it was")) } else { Ok(file) }
}

/// Opens something in an open folder, or a stream of an open file, by name.
pub fn open_in(folder: &File, name: &[u16], access: u32, share: u32) -> io::Result<File> {
    const JUST_THAT: u32 = FILE_OPEN_REPARSE_POINT | FILE_OPEN_FOR_BACKUP_INTENT | FILE_SYNCHRONOUS_IO_NONALERT;
    reach(folder, name, access, share, FILE_OPEN, JUST_THAT, null())
}

/// Makes something new in an open folder. Fails if there is anything there
/// already. `room` is how much space to set aside.
pub fn make_in(folder: &File, name: &[u16], directory: bool, room: u64) -> io::Result<File> {
    let (kind, access) = match directory {
        true => (FILE_DIRECTORY_FILE, FILE_LIST_DIRECTORY | FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY),
        false => (FILE_NON_DIRECTORY_FILE, FILE_READ_DATA | FILE_WRITE_DATA),
    };
    let access = access | FILE_WRITE_ATTRIBUTES | FILE_WRITE_EA | READ_CONTROL | WRITE_DAC;
    let how = kind | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT;
    let room = i64::try_from(room).map_err(io::Error::other)?;
    reach(folder, name, access, FILE_SHARE_READ, FILE_CREATE, how, &room)
}

/// Whether a name could lead out of the folder it is said to be in. Windows
/// never makes one like that, but a drive can be prepared to have some.
pub fn leads_away(name: &[u16]) -> bool {
    const DOT: u16 = b'.' as u16;
    matches!(name, [] | [DOT] | [DOT, DOT]) || !crate::scan::possible(name)
}

fn reach(folder: &File, name: &[u16], access: u32, share: u32, what: u32, how: u32, room: *const i64) -> io::Result<File> {
    if leads_away(name) {
        return Err(io::Error::other("that name can't be right"));
    }
    let length = u16::try_from(name.len() * 2).map_err(io::Error::other)?;
    let name = UNICODE_STRING { Length: length, MaximumLength: length, Buffer: name.as_ptr() as _ };
    let about = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: folder.as_raw_handle() as _,
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE,
        SecurityDescriptor: null(),
        SecurityQualityOfService: null(),
    };
    let mut handle = null_mut();
    let mut io: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    let access = access | SYNCHRONIZE | FILE_READ_ATTRIBUTES;
    status(unsafe {
        NtCreateFile(&mut handle, access, &about, &mut io, room, FILE_ATTRIBUTE_NORMAL, share, what, how, null(), 0)
    })?;
    Ok(unsafe { File::from_raw_handle(handle as _) })
}

// ---- Who may do what ---------------------------------------------------------

/// Whether this runs as an administrator.
pub fn elevated() -> bool {
    static YES: OnceLock<bool> = OnceLock::new();
    *YES.get_or_init(|| unsafe { IsUserAnAdmin() != 0 })
}

/// Whether this has more rights than the person's other programs. With the
/// prompts of Windows turned off, all of them have the same.
pub fn raised() -> bool {
    let (mut mine, mut kind, mut size) = (null_mut(), 0i32, 0u32);
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut mine) } == 0 {
        return elevated();
    }
    let mine = unsafe { OwnedHandle::from_raw_handle(mine as _) };
    let ok = unsafe { GetTokenInformation(mine.as_raw_handle() as _, TokenElevationType, &mut kind as *mut i32 as _, 4, &mut size) };
    ok != 0 && kind == TokenElevationTypeFull
}

/// What this person's programs may do when Windows hasn't been asked for more.
fn ordinary() -> io::Result<OwnedHandle> {
    let owned = |h: HANDLE| unsafe { OwnedHandle::from_raw_handle(h as _) };
    let (mut mine, mut less) = (null_mut(), null_mut());
    let access = TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_IMPERSONATE | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT;
    done(unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut mine) })?;
    let mine = owned(mine);
    let raw = |h: &OwnedHandle| h.as_raw_handle() as HANDLE;
    done(unsafe { CreateRestrictedToken(raw(&mine), LUA_TOKEN, 0, null(), 0, null(), 0, null(), &mut less) })?;
    let less = owned(less);

    // What gets made belongs to the person and not to all administrators.
    let mut user = [0u64; 16];
    let mut size = size_of_val(&user) as u32;
    unsafe {
        done(GetTokenInformation(raw(&mine), TokenUser, user.as_mut_ptr() as _, size, &mut size))?;
        let user = &*(user.as_ptr() as *const TOKEN_USER);
        let owner = TOKEN_OWNER { Owner: user.User.Sid };
        done(SetTokenInformation(raw(&less), TokenOwner, &owner as *const _ as _, size_of_val(&owner) as u32))?;
    }
    const IS_A_LEVEL: u32 = 0x20;
    let mut level = [0u64; 9];
    let mut size = size_of_val(&level) as u32;
    unsafe {
        done(CreateWellKnownSid(WinMediumLabelSid, null_mut(), level.as_mut_ptr() as _, &mut size))?;
        let label = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES { Sid: level.as_mut_ptr() as _, Attributes: IS_A_LEVEL },
        };
        let size = size_of_val(&label) as u32 + size;
        done(SetTokenInformation(raw(&less), TokenIntegrityLevel, &label as *const _ as _, size))?;
    }
    Ok(less)
}

/// Does something with no more than the person's ordinary rights, on this
/// thread only. Nothing in `job` may hand work to other threads.
pub fn as_user<T>(job: impl FnOnce() -> T) -> io::Result<T> {
    if !elevated() {
        return Ok(job());
    }
    with_less(job)
}

fn with_less<T>(job: impl FnOnce() -> T) -> io::Result<T> {
    struct Back;
    impl Drop for Back {
        fn drop(&mut self) {
            if unsafe { RevertToSelf() } == 0 {
                // Carrying on with the wrong rights would be worse.
                std::process::abort();
            }
        }
    }
    static LESS: OnceLock<Option<OwnedHandle>> = OnceLock::new();
    let token = LESS.get_or_init(|| ordinary().ok());
    let token = token.as_ref().ok_or_else(|| io::Error::other("Windows won't lend out fewer rights"))?;
    done(unsafe { ImpersonateLoggedOnUser(token.as_raw_handle() as _) })?;
    let _back = Back;
    Ok(job())
}

/// Whether another program has this open as well. What it may do with it stays
/// as it was then, even if the rules have become stricter since.
pub fn others_have(file: &File) -> bool {
    // How many there are, and the number of each.
    let mut found = [0usize; 64];
    let mut io: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    let size = size_of_val(&found) as u32;
    let result = unsafe { NtQueryInformationFile(file.as_raw_handle() as _, &mut io, found.as_mut_ptr() as _, size, FileProcessIdsUsingFileInformation) };
    let many = found[0] as u32 as usize;
    result < 0 || found[1..].iter().take(many).any(|id| *id != std::process::id() as usize)
}

/// Whether something that is open belongs to whoever runs this, and not to
/// somebody else who uses this PC.
pub fn is_mine(file: &File) -> io::Result<bool> {
    let (mut owner, mut about) = (null_mut(), null_mut());
    code(unsafe {
        GetSecurityInfo(file.as_raw_handle() as _, SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION, &mut owner, null_mut(), null_mut(), null_mut(), &mut about)
    })?;
    let _about = Rules(about);
    let mut me = null_mut();
    done(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut me) })?;
    let me = unsafe { OwnedHandle::from_raw_handle(me as _) };
    // What an administrator makes belongs to all of them.
    for who in [TokenUser, TokenOwner] {
        let mut found = [0u64; 16];
        let mut size = size_of_val(&found) as u32;
        done(unsafe { GetTokenInformation(me.as_raw_handle() as _, who, found.as_mut_ptr() as _, size, &mut size) })?;
        // Both start with where the name of that person or group is.
        let sid = found[0] as PSID;
        if !owner.is_null() && unsafe { EqualSid(owner, sid) } != 0 {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether a program without administrator rights may do this there.
fn anybody_may(path: &Path, access: u32) -> bool {
    let tried = as_user(|| {
        fs::OpenOptions::new()
            .access_mode(access)
            .share_mode(ANYBODY)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .map(drop)
    });
    match tried {
        Ok(Ok(())) => true,
        // Allowed, only not right now.
        Ok(Err(e)) => matches!(e.raw_os_error(), Some(32 | 33)),
        // When in doubt, yes.
        Err(_) => true,
    }
}

/// Whether a program without administrator rights could put something else
/// at this path: by moving it away, or any folder on the way there.
pub fn replaceable(path: &Path) -> bool {
    path.ancestors()
        .filter(|p| p.parent().is_some())
        .any(|p| [DELETE, WRITE_DAC, WRITE_OWNER].into_iter().any(|access| anybody_may(p, access)))
}

/// Whether such a program could change this file, or what is in this folder.
pub fn changeable(path: &Path) -> bool {
    // The same bits stand for adding files and folders.
    [FILE_WRITE_DATA, FILE_APPEND_DATA].into_iter().any(|access| anybody_may(path, access)) || replaceable(path)
}

/// Whether a program that runs from here could be tampered with before it is
/// started as an administrator.
pub fn unsafe_to_elevate(program: &Path) -> bool {
    let program = fs::canonicalize(program).unwrap_or_else(|_| program.to_path_buf());
    // Windows looks for a program's libraries beside it first.
    changeable(&program) || program.parent().is_none_or(changeable)
}

// ---- Permissions -------------------------------------------------------------

/// Windows' short way of writing down who may do what.
struct Rules(PSECURITY_DESCRIPTOR);

impl Rules {
    fn read(text: &str) -> io::Result<Rules> {
        let mut rules = null_mut();
        done(unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(wide(text).as_ptr(), SDDL_REVISION_1, &mut rules, null_mut())
        })?;
        Ok(Rules(rules))
    }
}

impl Drop for Rules {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0 as _) };
    }
}

/// Who may do what with something that is open, and who owns it if asked.
pub fn rules(file: &File, owner: bool) -> io::Result<String> {
    let what = DACL_SECURITY_INFORMATION | if owner { OWNER_SECURITY_INFORMATION } else { 0 };
    let mut found = null_mut();
    code(unsafe {
        GetSecurityInfo(file.as_raw_handle() as _, SE_FILE_OBJECT, what, null_mut(), null_mut(), null_mut(), null_mut(), &mut found)
    })?;
    let found = Rules(found);
    let mut text = null_mut();
    done(unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(found.0, SDDL_REVISION_1, what, &mut text, null_mut())
    })?;
    let read = unsafe { read_text(text) };
    unsafe { LocalFree(text as _) };
    Ok(read)
}

pub fn set_rules(file: &File, text: &str) -> io::Result<()> {
    let rules = Rules::read(text)?;
    let (mut there, mut acl, mut usual) = (0, null_mut(), 0);
    done(unsafe { GetSecurityDescriptorDacl(rules.0, &mut there, &mut acl, &mut usual) })?;
    let alone = if text.starts_with("D:P") { PROTECTED_DACL_SECURITY_INFORMATION } else { UNPROTECTED_DACL_SECURITY_INFORMATION };
    let what = DACL_SECURITY_INFORMATION | alone;
    code(unsafe { SetSecurityInfo(file.as_raw_handle() as _, SE_FILE_OBJECT, what, null_mut(), null_mut(), acl, null()) })
}

/// The rules to give a copy, so that it is as well protected as the original.
/// `None` if it gets the same ones from the folder it is in. The `top` folder
/// can't count on that, because it is going to be in another one.
pub fn rules_to_keep(text: &str, top: bool) -> Option<String> {
    let start = text.find("D:")? + 2;
    let end = text[start..].find('(').map_or(text.len(), |at| start + at);
    let alone = text[start..end].contains('P');
    let mut kept = String::new();
    let (mut depth, mut from) = (0, end);
    for (at, c) in text[end..].char_indices().map(|(at, c)| (at + end, c)) {
        match c {
            '(' => {
                if depth == 0 {
                    from = at + 1;
                }
                depth += 1;
            }
            ')' => {
                depth -= 1;
                if depth == 0 {
                    // Its kind, how it is passed on, and the rest.
                    let mut parts = text[from..at].splitn(3, ';');
                    let (kind, flags, rest) = (parts.next()?, parts.next()?, parts.next()?);
                    let flags: Vec<&str> = (0..flags.len()).step_by(2).filter_map(|i| flags.get(i..i + 2)).collect();
                    let handed_down = flags.contains(&"ID");
                    if top || alone || !handed_down {
                        let flags: String = flags.into_iter().filter(|f| *f != "ID").collect();
                        kept += &format!("({kind};{flags};{rest})");
                    }
                }
            }
            _ => {}
        }
    }
    match top || alone {
        true => Some(format!("D:P{kept}")),
        false => (!kept.is_empty()).then(|| format!("D:{kept}")),
    }
}

/// Makes a folder that has these rules from the first moment on. Fails if
/// there is anything there already.
pub fn make_folder(path: &Path, rules: &str) -> io::Result<()> {
    let rules = Rules::read(rules)?;
    let about = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: rules.0,
        bInheritHandle: 0,
    };
    done(unsafe { CreateDirectoryW(wide(&path.to_string_lossy()).as_ptr(), &about) })
}

/// Deletes the folder that versions 0.3.0 to 0.3.2 made for running as
/// administrator. Says whether it is gone.
pub fn forget_private() -> bool {
    let Some(around) = known(&FOLDERID_ProgramData) else { return true };
    let path = crate::scan::long(&format!("{around}\\Stowaway"));
    fs::symlink_metadata(&path).is_err() || crate::delete::remove(&path).is_ok()
}

/// Makes a pipe for one other program on this PC, chosen by these rules. Fails
/// if there is one with that name.
pub fn make_pipe(name: &str, rules: &str) -> io::Result<File> {
    const ROOM: u32 = 1 << 20;
    let rules = Rules::read(rules)?;
    let about = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: rules.0,
        bInheritHandle: 0,
    };
    let kind = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS;
    let open = PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE;
    let pipe = unsafe { CreateNamedPipeW(wide(name).as_ptr(), open, kind, 1, ROOM, ROOM, 0, &about) };
    if pipe == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_handle(pipe as _) })
}

/// Whether the other program has opened the pipe. From then on, reading and
/// writing wait for it.
pub fn somebody_there(pipe: &File) -> io::Result<bool> {
    let handle = pipe.as_raw_handle() as HANDLE;
    let ok = unsafe { ConnectNamedPipe(handle, null_mut()) };
    let e = io::Error::last_os_error();
    match e.raw_os_error().map(|code| code as u32) {
        _ if ok != 0 => Ok(false),
        Some(ERROR_PIPE_LISTENING) => Ok(false),
        Some(ERROR_PIPE_CONNECTED) => {
            let kind = PIPE_READMODE_BYTE | PIPE_WAIT;
            done(unsafe { SetNamedPipeHandleState(handle, &kind, null(), null()) }).map(|()| true)
        }
        _ => Err(e),
    }
}

/// Waits until somebody opens the pipe, however long that takes.
pub fn wait_for_somebody(pipe: &File) -> io::Result<()> {
    let handle = pipe.as_raw_handle() as HANDLE;
    let kind = PIPE_READMODE_BYTE | PIPE_WAIT;
    done(unsafe { SetNamedPipeHandleState(handle, &kind, null(), null()) })?;
    if unsafe { ConnectNamedPipe(handle, null_mut()) } != 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    if e.raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32) { Ok(()) } else { Err(e) }
}

/// Lets the other one finish reading, and is ready for the next.
pub fn say_goodbye(pipe: &File) {
    let handle = pipe.as_raw_handle() as HANDLE;
    unsafe {
        FlushFileBuffers(handle);
        DisconnectNamedPipe(handle);
    }
}

/// Writes a file all or not at all: the old one stays until the new one is
/// whole.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap_or(path))?;
    let new = path.with_extension("new");
    let written = fs::write(&new, bytes).and_then(|()| fs::rename(&new, path));
    if written.is_err() {
        let _ = fs::remove_file(&new);
    }
    written
}

/// The rules for a folder with a program in it that is about to be started
/// as an administrator: whoever made it can only read it or delete it.
pub const BEING_FILLED: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)";
pub const FINISHED: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;GRGXSD;;;OW)";

/// For tests: whether something becomes true within a few seconds. Programs
/// take a moment to start and to end.
#[cfg(test)]
pub fn soon(is: impl Fn() -> bool) -> bool {
    (0..250).any(|_| is() || {
        std::thread::sleep(std::time::Duration::from_millis(20));
        false
    })
}

/// For tests: runs a small Windows tool without a black window flashing up.
#[cfg(test)]
pub fn silently(program: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut command = std::process::Command::new(program);
    command.creation_flags(NO_WINDOW);
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;

    fn yard(name: &str) -> PathBuf {
        let dir = fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("stowaway-guard-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn junction(at: &Path, to: &Path) {
        let plain = |p: &Path| p.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        let made = crate::guard::silently("cmd").args(["/c", "mklink", "/J", &plain(at), &plain(to)]).output().unwrap();
        assert!(made.status.success());
    }

    #[test]
    fn rules_are_kept_when_something_moves() {
        let all = "O:BAG:SYD:PAI(A;OICIID;FA;;;SY)(A;ID;0x1200a9;;;BU)(XA;OICIID;FX;;;WD;(@User.x == (1)))";
        assert_eq!(rules_to_keep(all, true).unwrap(), "D:P(A;OICI;FA;;;SY)(A;;0x1200a9;;;BU)(XA;OICI;FX;;;WD;(@User.x == (1)))");
        // Everything comes from the folder around it.
        assert_eq!(rules_to_keep("D:AI(A;OICIID;FA;;;SY)(A;ID;FA;;;BA)", false), None);
        // One of its own on top of that.
        assert_eq!(rules_to_keep("D:AI(D;;FA;;;WD)(A;ID;FA;;;BA)", false).unwrap(), "D:(D;;FA;;;WD)");
        assert_eq!(rules_to_keep("D:P(A;;FA;;;BA)", false).unwrap(), "D:P(A;;FA;;;BA)");
        // Nobody at all, which is a rule too.
        assert_eq!(rules_to_keep("D:P", false).unwrap(), "D:P");
        assert_eq!(rules_to_keep("O:BA", false), None);
    }

    #[test]
    fn a_link_on_the_way_is_noticed() {
        let dir = yard("way");
        fs::create_dir_all(dir.join("real/inner")).unwrap();
        fs::write(dir.join("real/inner/a.txt"), "x").unwrap();
        junction(&dir.join("link"), &dir.join("real"));
        assert!(open(&dir.join(r"real\inner\a.txt"), FILE_READ_DATA).is_ok());
        assert!(open(&dir.join(r"link\inner\a.txt"), FILE_READ_DATA).is_err());
        assert!(open_folder(&dir.join("link")).is_err());

        // Work goes on in the folder that was opened, whatever is put there.
        let folder = open_shared(&dir.join("real"), FILE_LIST_DIRECTORY | FILE_ADD_FILE, ANYBODY).unwrap();
        fs::rename(dir.join("real"), dir.join("aside")).unwrap();
        fs::create_dir(dir.join("elsewhere")).unwrap();
        junction(&dir.join("real"), &dir.join("elsewhere"));
        let name: Vec<u16> = Path::new("new.txt").as_os_str().encode_wide().collect();
        make_in(&folder, &name, false, 0).unwrap();
        assert!(make_in(&folder, &name, false, 0).is_err(), "wrote over something");
        assert!(dir.join("aside/new.txt").exists() && !dir.join("elsewhere/new.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A prepared drive could have names that lead somewhere else.
    #[test]
    fn a_name_stays_in_its_folder() {
        let dir = yard("name");
        fs::create_dir_all(dir.join("precious")).unwrap();
        fs::create_dir_all(dir.join("folder")).unwrap();
        fs::write(dir.join("precious/a.txt"), "x").unwrap();
        junction(&dir.join(r"folder\link"), &dir.join("precious"));
        let folder = open_folder(&dir.join("folder")).unwrap();
        let open = |name: &str| open_in(&folder, &name.encode_utf16().collect::<Vec<_>>(), FILE_READ_DATA, ANYBODY);
        assert!(open("link").is_ok());
        for name in [r"link\a.txt", r"\a.txt", "link/a.txt", "", ".", "..", "link\0"] {
            assert!(open(name).is_err(), "{name:?}");
        }
        drop(folder);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn knows_what_others_could_swap() {
        let dir = yard("swap");
        assert!(changeable(&dir) && replaceable(&dir) && unsafe_to_elevate(&dir.join("x.exe")));
        let windows = PathBuf::from(crate::system::windows_folder());
        assert!(!changeable(&windows.join("System32")) && !unsafe_to_elevate(&windows.join("explorer.exe")));
        let programs = PathBuf::from(known(&FOLDERID_ProgramFiles).unwrap());
        assert!(!changeable(&programs));
        // Locked: whoever made it can't add to it or change that any more.
        let locked = dir.join("locked");
        make_folder(&locked, BEING_FILLED).unwrap();
        fs::write(locked.join("setup.exe"), "x").unwrap();
        for path in [locked.join("setup.exe"), locked.clone()] {
            set_rules(&open(&path, READ_CONTROL | WRITE_DAC).unwrap(), FINISHED).unwrap();
        }
        assert!(fs::write(locked.join("version.dll"), "x").is_err(), "something was planted beside it");
        assert!(fs::write(locked.join("setup.exe"), "y").is_err());
        assert!(open(&locked, WRITE_DAC).is_err() && open(&locked.join("setup.exe"), WRITE_DAC).is_err());
        assert_eq!(fs::read_to_string(locked.join("setup.exe")).unwrap(), "x");
        fs::remove_file(locked.join("setup.exe")).unwrap();
        fs::remove_dir(&locked).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn notices_who_else_has_it_open() {
        let dir = yard("open");
        let folder = open_folder(&dir).unwrap();
        // The virus scanner may be having a look at it.
        assert!(soon(|| !others_have(&folder)));
        // A program holds on to the folder it was started in.
        let mut other = silently("ping").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).current_dir(&dir).spawn().unwrap();
        let noticed = soon(|| others_have(&folder));
        other.kill().unwrap();
        other.wait().unwrap();
        assert!(noticed && soon(|| !others_have(&folder)));
        drop(folder);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn knows_whose_something_is() {
        let dir = yard("whose");
        fs::write(dir.join("a.txt"), "x").unwrap();
        assert!(is_mine(&open(&dir.join("a.txt"), READ_CONTROL).unwrap()).unwrap());
        let windows = PathBuf::from(crate::system::windows_folder());
        let theirs = open_shared(&fs::canonicalize(windows.join("explorer.exe")).unwrap(), READ_CONTROL, ANYBODY).unwrap();
        assert!(!is_mine(&theirs).unwrap());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fewer_rights_are_enough_for_ones_own_files() {
        let dir = yard("less");
        let made = with_less(|| fs::write(dir.join("a.txt"), "x").map(|()| unsafe { IsUserAnAdmin() }));
        assert_eq!(made.unwrap().unwrap(), 0);
        assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "x");
        fs::remove_dir_all(&dir).unwrap();
    }
}
