//! "Create shortcut" on a game's page: a link on the Windows desktop, an entry in a Linux app menu,
//! and the Dynamic Launcher portal in a Flatpak, whose sandbox cannot write the host's menu. Each
//! runs `nightjar --host <PC> --app <game> --keep-open`, which goes on as Play in the window does.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use crate::hosts::Waker;

/// The game a shortcut starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub title: String,
    pub pc: String,
    /// The PC's key in Nightjar's list, as `--host` finds it.
    pub host: String,
    /// The app's UUID, or its name on a PC that gives none, as `--app` finds it.
    pub app: String,
}

/// A shortcut being made, with the game's title for the message about it.
pub struct Pending {
    pub title: String,
    /// `Ok(false)`: the player closed the desktop's question.
    pub answer: Receiver<Result<bool, String>>,
}

/// Whether this system has a place for a shortcut. Steam's Game Mode and a bare console have no
/// desktop or menu to find one in.
pub fn offered() -> bool {
    cfg!(any(windows, target_os = "linux"))
        && !crate::handheld::gamescope()
        && !crate::kms::active()
}

/// Makes the shortcut off the UI thread: a portal asks the player first.
pub fn create(target: Target, waker: Waker) -> Pending {
    let (sender, answer) = channel();
    let title = target.title.clone();
    std::thread::spawn(move || {
        let _ = sender.send(make(&target));
        waker();
    });
    Pending { title, answer }
}

fn arguments(target: &Target) -> [String; 5] {
    [
        "--host".into(),
        target.host.clone(),
        "--app".into(),
        target.app.clone(),
        "--keep-open".into(),
    ]
}

/// One argument as Windows programs read their command line: quoted, with the quotes inside and
/// the backslashes before them escaped.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_argument(argument: &str) -> String {
    let mut out = String::from("\"");
    let mut backslashes = 0;
    for c in argument.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            c => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

/// The link's file name. It names the PC too, so it never replaces the shortcut a store made for the
/// same game. `copy` counts from 1 through games of one title on PCs of one name.
#[cfg_attr(not(windows), allow(dead_code))]
fn link_name(target: &Target, copy: u32) -> String {
    let clean = |text: &str, most: usize| {
        // A mark that turns text round could dress the name up as another file's.
        let text: String = nightjar_policy::hosts::pairing::strip_bidi_controls(text)
            .chars()
            .filter(|c| !c.is_control() && !r#"<>:"/\|?*"#.contains(*c))
            .take(most)
            .collect();
        text.trim().to_owned()
    };
    let name = format!("{} ({})", clean(&target.title, 100), clean(&target.pc, 40));
    if copy == 1 {
        format!("{name}.lnk")
    } else {
        format!("{name} ({copy}).lnk")
    }
}

/// Where the link goes: over this game's own from before, never over another file. `starts` gives
/// what a file that is there starts, and nothing when it is no link that can be read.
#[cfg_attr(not(windows), allow(dead_code))]
fn link_path(
    dir: &Path,
    target: &Target,
    line: &str,
    starts: impl Fn(&Path) -> Option<String>,
) -> PathBuf {
    let mut copy = 1;
    loop {
        let path = dir.join(link_name(target, copy));
        // A file that cannot be looked at counts as free: writing it then says why.
        if !path.try_exists().unwrap_or(false) || starts(&path).as_deref() == Some(line) {
            return path;
        }
        copy += 1;
    }
}

/// The entry's file name: one for each game of each PC, the same on every press.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn entry_id(target: &Target) -> String {
    // FNV-1a: the standard library's hasher may change between versions.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in target
        .host
        .bytes()
        .chain([0])
        .chain(target.app.bytes())
        .map(|b| b.to_ascii_lowercase())
    {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{}.game-{hash:016x}.desktop", crate::autostart::APP_ID)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn exec_line(program: &Path, target: &Target) -> String {
    let mut line = crate::autostart::exec_field(program);
    for argument in arguments(target) {
        line.push(' ');
        line.push_str(&crate::autostart::exec_field(Path::new(&argument)));
    }
    line
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn desktop_entry(program: &Path, target: &Target) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={}\nExec={}\nTryExec={}\nIcon={}\nTerminal=false\nCategories=Game;\n",
        // A name takes the escapes a path does, and nothing else.
        crate::autostart::try_exec_field(Path::new(&target.title)),
        exec_line(program, target),
        crate::autostart::try_exec_field(program),
        crate::autostart::APP_ID,
    )
}

#[cfg(windows)]
fn make(target: &Target) -> Result<bool, String> {
    let desktop = directories::UserDirs::new()
        .and_then(|dirs| dirs.desktop_dir().map(Path::to_path_buf))
        .ok_or_else(|| {
            crate::strings::tr("Nightjar found no place for it on this computer.").to_owned()
        })?;
    write_link(&desktop, target).map(|()| true)
}

/// Writes the link into `dir`, on a thread that has not entered COM another way.
#[cfg(windows)]
fn write_link(dir: &Path, target: &Target) -> Result<(), String> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IPersistFile, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{HSTRING, Interface};

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let line = arguments(target)
        .iter()
        .map(|argument| windows_argument(argument))
        .collect::<Vec<_>>()
        .join(" ");
    let starts = |link: &Path| -> windows::core::Result<String> {
        // As long as a Windows command line gets, so nothing is cut off.
        let mut text = vec![0_u16; 32 * 1024];
        // SAFETY: COM is initialised on this thread; the call writes no more than `text` holds.
        unsafe {
            let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            shell
                .cast::<IPersistFile>()?
                .Load(&HSTRING::from(link), STGM_READ)?;
            shell.GetArguments(&mut text)?;
        }
        let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
        Ok(String::from_utf16_lossy(&text[..end]))
    };
    let write = || -> windows::core::Result<()> {
        let link = link_path(dir, target, &line, |link| starts(link).ok());
        // SAFETY: COM is initialised on this thread, and every string lives across its call.
        unsafe {
            let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            shell.SetPath(&HSTRING::from(exe.as_path()))?;
            shell.SetArguments(&HSTRING::from(line.as_str()))?;
            if let Some(dir) = exe.parent() {
                shell.SetWorkingDirectory(&HSTRING::from(dir))?;
            }
            shell.SetIconLocation(&HSTRING::from(exe.as_path()), 0)?;
            shell
                .cast::<IPersistFile>()?
                .Save(&HSTRING::from(link.as_path()), true)
        }
    };
    // SAFETY: this thread leaves COM again below if it entered here.
    let entered = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let written = entered.ok().and_then(|()| write());
    if entered.is_ok() {
        // SAFETY: matches the CoInitializeEx above; `write` dropped its interfaces.
        unsafe { CoUninitialize() };
    }
    written.map_err(|e| e.message())
}

#[cfg(target_os = "linux")]
fn make(target: &Target) -> Result<bool, String> {
    if Path::new("/.flatpak-info").exists() {
        return portal::install(target);
    }
    let program = crate::autostart::this_program().ok_or_else(|| {
        crate::strings::tr("Nightjar found no place for it on this computer.").to_owned()
    })?;
    let dir = directories::BaseDirs::new()
        .map(|dirs| dirs.data_dir().join("applications"))
        .ok_or_else(|| {
            crate::strings::tr("Nightjar found no place for it on this computer.").to_owned()
        })?;
    write_entry(&dir, &program, target).map(|()| true)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn write_entry(dir: &Path, program: &Path, target: &Target) -> Result<(), String> {
    let path = dir.join(entry_id(target));
    let failed = |e: std::io::Error| format!("{}: {e}", path.display());
    std::fs::create_dir_all(dir).map_err(failed)?;
    std::fs::write(&path, desktop_entry(program, target)).map_err(failed)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn make(_target: &Target) -> Result<bool, String> {
    Err(String::new())
}

/// `org.freedesktop.portal.DynamicLauncher`: the desktop shows the name and the icon, and writes the
/// entry on the host once the player agrees.
#[cfg(target_os = "linux")]
mod portal {
    use std::collections::HashMap;
    use std::path::Path;

    use zbus::zvariant::{OwnedValue, Structure, Value};

    use super::{Target, entry_id, exec_line};
    use crate::autostart::portal::{ask, failed, proxy};
    use crate::strings::tr;

    const INTERFACE: &str = "org.freedesktop.portal.DynamicLauncher";
    const ICON: &[u8] = include_bytes!("../packaging/icons/256.png");

    pub fn install(target: &Target) -> Result<bool, String> {
        // GLib's serialized GBytesIcon, the only kind the portal takes.
        let icon = Value::from(Structure::from(("bytes", Value::from(ICON.to_vec()))));
        let title = target.title.clone();
        let (connection, code, results) = ask(INTERFACE, "launcher", move |portal, token| {
            let options: HashMap<&str, Value> =
                HashMap::from([("handle_token", Value::from(token))]);
            portal.call("PrepareInstall", &("", title.as_str(), &icon, options))
        })?;
        match code {
            0 => {}
            1 => return Ok(false),
            _ => return Err(tr("The desktop did not allow it.").to_owned()),
        }
        let token = results
            .get("token")
            .and_then(|value: &OwnedValue| <&str>::try_from(value).ok())
            .ok_or_else(|| tr("The desktop portal did not answer.").to_owned())?;
        // The portal adds the name and the icon, and turns the command into a `flatpak run`.
        let entry = format!(
            "[Desktop Entry]\nType=Application\nExec={}\nTerminal=false\nCategories=Game;\n",
            exec_line(Path::new("nightjar"), target)
        );
        proxy(&connection, INTERFACE)
            .and_then(|portal| {
                portal.call::<_, _, ()>(
                    "Install",
                    &(
                        token,
                        entry_id(target),
                        entry,
                        HashMap::<&str, Value>::new(),
                    ),
                )
            })
            .map_err(failed)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(title: &str) -> Target {
        Target {
            title: title.into(),
            pc: "Den".into(),
            host: "0A1B".into(),
            app: "c0ffee".into(),
        }
    }

    #[test]
    fn a_shortcut_starts_its_game_as_the_command_line_reads_it() {
        let parsed = crate::cli::parse(arguments(&target("Hades")).map(std::ffi::OsString::from));
        let Ok(crate::cli::Parsed::Launch(launch)) = parsed else {
            panic!("the shortcut's own words are a start");
        };
        assert_eq!(launch.host, "0A1B");
        assert_eq!(launch.app.as_deref(), Some("c0ffee"));
        assert!(launch.keep_open && !launch.quit_on_exit);
    }

    #[test]
    fn a_name_with_quotes_stays_one_windows_argument() {
        assert_eq!(windows_argument("Hades II"), r#""Hades II""#);
        assert_eq!(windows_argument(r#"a "b" c"#), r#""a \"b\" c""#);
        assert_eq!(windows_argument(r"ends\"), r#""ends\\""#);
        assert_eq!(windows_argument(r#"x\" --kms"#), r#""x\\\" --kms""#);
    }

    #[test]
    fn a_link_is_named_after_the_game_and_the_pc_in_a_name_windows_takes() {
        assert_eq!(
            link_name(&target("Hades: II / \"Early\"?"), 1),
            "Hades II  Early (Den).lnk"
        );
        assert!(link_name(&target(&"x".repeat(400)), 1).len() < 160);
        assert_eq!(link_name(&target("Ha\u{202e}des"), 1), "Hades (Den).lnk");
        // Whatever the PC calls its game, the link stays a file on the desktop.
        for hostile in ["..\\..\\Start Menu\\x", "../../x", "C:x", ""] {
            let name = link_name(&target(hostile), 1);
            assert!(
                !name.contains(['\\', '/', ':']) && name.ends_with("(Den).lnk"),
                "{name}"
            );
        }
    }

    #[test]
    fn two_games_of_one_title_get_a_link_each_and_the_same_game_keeps_its_own() {
        let dir = std::env::temp_dir().join(format!("nightjar-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // The stand-in for a link holds what it starts as text.
        let make = |app: &str| {
            let mut target = target("Hades");
            target.app = app.into();
            let line = arguments(&target).join(" ");
            let path = link_path(&dir, &target, &line, |link| {
                std::fs::read_to_string(link).ok()
            });
            std::fs::write(&path, line).unwrap();
            path.file_name().unwrap().to_string_lossy().into_owned()
        };
        assert_eq!(make("steam"), "Hades (Den).lnk");
        assert_eq!(make("gog"), "Hades (Den) (2).lnk");
        assert_eq!(make("steam"), "Hades (Den).lnk");
        assert_eq!(make("gog"), "Hades (Den) (2).lnk");
        // Neither is a file of that name which is no link of ours.
        std::fs::write(dir.join("Hades (Den).lnk"), [0xff, 0xfe]).unwrap();
        assert_eq!(make("steam"), "Hades (Den) (3).lnk");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Against the Windows shell itself: a link has to give back the very words it was given.
    #[cfg(windows)]
    #[test]
    fn windows_finds_a_game_s_own_link_again() {
        let dir = std::env::temp_dir().join(format!("nightjar-shell-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut target = target("Hades");
        for app in [r#"Ha "des" \"#, "gog", r#"Ha "des" \"#, "gog"] {
            target.app = app.into();
            write_link(&dir, &target).unwrap();
        }
        let mut names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|file| file.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["Hades (Den) (2).lnk", "Hades (Den).lnk"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_entry_keeps_its_file_and_no_title_can_add_a_line() {
        let a = target("Hades");
        let mut renamed = target("Hades II");
        renamed.host = "0a1b".into();
        assert_eq!(entry_id(&a), entry_id(&renamed));
        let mut other = target("Hades");
        other.app = "decaf".into();
        assert_ne!(entry_id(&a), entry_id(&other));

        let entry = desktop_entry(Path::new("/opt/nightjar"), &target("One\nExec=evil"));
        assert_eq!(entry.lines().filter(|l| l.starts_with("Exec=")).count(), 1);
        assert!(entry.contains("\nName=One\\nExec=evil\n"));
        assert!(entry.contains(
            "\nExec=\"/opt/nightjar\" \"--host\" \"0A1B\" \"--app\" \"c0ffee\" \"--keep-open\"\n"
        ));
    }

    #[test]
    fn an_entry_is_written_again_in_place() {
        let dir = std::env::temp_dir().join(format!("nightjar-shortcut-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let program = Path::new("/opt/nightjar");
        write_entry(&dir, program, &target("Hades")).unwrap();
        write_entry(&dir, program, &target("Hades II")).unwrap();
        let files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(files.len(), 1);
        let text = std::fs::read_to_string(files[0].path()).unwrap();
        assert!(text.contains("Name=Hades II"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
