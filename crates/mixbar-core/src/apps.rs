//! Turning PIDs into the apps a user recognises.
//!
//! Audio is very often produced by a helper rather than the app itself (Chrome's renderer
//! helpers, Safari's `com.apple.WebKit.GPU` XPC service, Electron helpers, ...). Mixbar groups
//! every process under the outermost `.app` bundle it lives in, falling back to the process that
//! is *responsible* for it (for XPC services and app extensions that live outside the bundle).

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::sys::{PROC_PIDPATHINFO_MAXSIZE, proc_listallpids, proc_pidpath, responsibility_get_pid_responsible_for_pid};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppIdentity {
    /// Stable settings key: the bundle identifier, or `proc:<name>` for bare executables.
    pub key: String,
    pub name: String,
    pub bundle_id: Option<String>,
    /// Path of the `.app` bundle, if any (Raycast and the menu use it for icons).
    pub path: Option<String>,
    /// Lives in a system location (CoreServices, /usr/libexec, ...).
    pub system: bool,
    /// Has no Dock presence (LSUIElement / LSBackgroundOnly) or is a bare executable.
    pub background: bool,
}

#[derive(Clone, Debug)]
struct BundleInfo {
    bundle_id: Option<String>,
    background: bool,
}

#[derive(Default)]
pub struct Resolver {
    bundles: HashMap<PathBuf, BundleInfo>,
}

pub fn pid_path(pid: i32) -> Option<String> {
    let mut buf = vec![0u8; PROC_PIDPATHINFO_MAXSIZE];
    let n = unsafe { proc_pidpath(pid, buf.as_mut_ptr() as *mut c_void, buf.len() as u32) };
    if n <= 0 {
        return None;
    }
    buf.truncate(n as usize);
    String::from_utf8(buf).ok()
}

pub fn responsible_pid(pid: i32) -> i32 {
    unsafe { responsibility_get_pid_responsible_for_pid(pid) }
}

pub fn all_pids() -> Vec<i32> {
    let estimate = unsafe { proc_listallpids(std::ptr::null_mut(), 0) }.max(256) as usize + 128;
    let mut pids = vec![0i32; estimate];
    let n = unsafe { proc_listallpids(pids.as_mut_ptr() as *mut c_void, (pids.len() * 4) as i32) };
    if n <= 0 {
        return Vec::new();
    }
    pids.truncate((n as usize).min(estimate));
    pids.retain(|&p| p > 0);
    pids
}

/// `/Applications/Foo.app/Contents/Frameworks/Helper.app/...` -> `/Applications/Foo.app`
pub fn outermost_app(path: &str) -> Option<&str> {
    path.find(".app/").map(|i| &path[..i + 4])
}

fn is_system_path(path: &str) -> bool {
    if path.contains("/Applications/") {
        return false; // /System/Applications, cryptex Safari, ...
    }
    ["/System/", "/usr/", "/bin/", "/sbin/", "/Library/Apple/", "/private/", "/Library/Developer/"]
        .iter()
        .any(|p| path.starts_with(p))
}

fn plist_bool(dict: &plist::Dictionary, key: &str) -> bool {
    match dict.get(key) {
        Some(plist::Value::Boolean(b)) => *b,
        Some(plist::Value::Integer(i)) => i.as_signed() == Some(1),
        Some(plist::Value::String(s)) => matches!(s.as_str(), "1" | "YES" | "yes" | "true"),
        _ => false,
    }
}

fn read_bundle(path: &Path) -> BundleInfo {
    let dict = plist::Value::from_file(path.join("Contents/Info.plist"))
        .ok()
        .and_then(|v| v.into_dictionary());
    match dict {
        Some(d) => BundleInfo {
            bundle_id: d.get("CFBundleIdentifier").and_then(|v| v.as_string()).map(str::to_owned),
            background: plist_bool(&d, "LSUIElement") || plist_bool(&d, "LSBackgroundOnly"),
        },
        None => BundleInfo { bundle_id: None, background: false },
    }
}

impl Resolver {
    pub fn app_identity(&mut self, app_path: &str) -> AppIdentity {
        let path = PathBuf::from(app_path);
        let info = self.bundles.entry(path.clone()).or_insert_with(|| read_bundle(&path)).clone();
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| app_path.to_owned());
        AppIdentity {
            key: info.bundle_id.clone().unwrap_or_else(|| format!("app:{app_path}")),
            name,
            bundle_id: info.bundle_id,
            path: Some(app_path.to_owned()),
            system: is_system_path(app_path),
            background: info.background,
        }
    }

    /// The app a process belongs to, for grouping and settings.
    pub fn identity(&mut self, pid: i32) -> Option<AppIdentity> {
        let path = pid_path(pid)?;
        if let Some(app) = outermost_app(&path) {
            return Some(self.app_identity(app));
        }
        if path.contains(".xpc/") || path.contains(".appex/") {
            let rpid = responsible_pid(pid);
            if rpid > 0 && rpid != pid
                && let Some(app) = pid_path(rpid).as_deref().and_then(outermost_app) {
                    return Some(self.app_identity(app));
                }
        }
        let name = Path::new(&path).file_name()?.to_string_lossy().into_owned();
        Some(AppIdentity {
            key: format!("proc:{name}"),
            name,
            bundle_id: None,
            path: None,
            system: is_system_path(&path),
            background: true,
        })
    }

    /// Main executables of running, Dock-visible app bundles: roughly what Cmd-Tab shows.
    pub fn running_apps(&mut self) -> Vec<(i32, AppIdentity)> {
        let mut out = Vec::new();
        for pid in all_pids() {
            let Some(path) = pid_path(pid) else { continue };
            let Some(app) = outermost_app(&path) else { continue };
            let rest = &path[app.len()..];
            if !rest.starts_with("/Contents/MacOS/") || rest.contains(".app/") {
                continue; // a nested helper, not the app itself
            }
            let identity = self.app_identity(app);
            if !identity.background && !identity.system {
                out.push((pid, identity));
            }
        }
        out
    }

    /// Find an installed (not necessarily running) app by name or bundle identifier.
    pub fn find_installed(&mut self, query: &str) -> Option<AppIdentity> {
        let mut dirs: Vec<PathBuf> = [
            "/Applications",
            "/Applications/Utilities",
            "/System/Applications",
            "/System/Applications/Utilities",
            "/System/Volumes/Preboot/Cryptexes/App/System/Applications",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(Path::new(&home).join("Applications"));
        }
        let wanted = query.trim_end_matches(".app");
        for dir in dirs {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("app") {
                    continue;
                }
                let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let path_str = path.to_string_lossy().into_owned();
                if stem.eq_ignore_ascii_case(wanted) {
                    return Some(self.app_identity(&path_str));
                }
                let identity = self.app_identity(&path_str);
                if identity.bundle_id.as_deref().is_some_and(|b| b.eq_ignore_ascii_case(query)) {
                    return Some(identity);
                }
            }
        }
        None
    }
}

/// Bundle identifier of the frontmost app, via LaunchServices' `lsappinfo` tool.
pub fn frontmost_bundle_id() -> Option<String> {
    let front = Command::new("/usr/bin/lsappinfo").arg("front").output().ok()?;
    let asn = String::from_utf8_lossy(&front.stdout).trim().to_owned();
    if asn.is_empty() {
        return None;
    }
    let info = Command::new("/usr/bin/lsappinfo").args(["info", "-only", "bundleid", &asn]).output().ok()?;
    parse_lsappinfo_bundle_id(&String::from_utf8_lossy(&info.stdout))
}

/// Accepts both `"CFBundleIdentifier"="com.x"` and the newer multi-line `bundleID="com.x"` forms.
fn parse_lsappinfo_bundle_id(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix("bundleID=").or_else(|| line.strip_prefix("\"CFBundleIdentifier\"="))?;
        let value = rest.trim().trim_matches('"');
        (!value.is_empty() && !value.contains("NULL")).then(|| value.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outermost_app_handles_nested_helpers() {
        let p = "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Versions/1/Helpers/Google Chrome Helper (Renderer).app/Contents/MacOS/Google Chrome Helper (Renderer)";
        assert_eq!(outermost_app(p), Some("/Applications/Google Chrome.app"));
        assert_eq!(outermost_app("/usr/bin/afplay"), None);
        assert_eq!(outermost_app("/Applications/Utilities/Foo.app/Contents/MacOS/Foo"), Some("/Applications/Utilities/Foo.app"));
    }

    #[test]
    fn system_paths() {
        assert!(is_system_path("/System/Library/CoreServices/Siri.app"));
        assert!(is_system_path("/usr/libexec/coreaudiod"));
        assert!(!is_system_path("/System/Applications/Music.app"));
        assert!(!is_system_path("/System/Volumes/Preboot/Cryptexes/App/System/Applications/Safari.app"));
        assert!(!is_system_path("/Applications/Spotify.app"));
    }

    #[test]
    fn lsappinfo_formats() {
        let new = "[ NULL ] ASN:0x0-0x17017: (in front) \n    bundleID=\"com.linear\"\n    bundle path=[ NULL ] \n";
        assert_eq!(parse_lsappinfo_bundle_id(new).as_deref(), Some("com.linear"));
        let old = "\"CFBundleIdentifier\"=\"com.apple.Terminal\"\n";
        assert_eq!(parse_lsappinfo_bundle_id(old).as_deref(), Some("com.apple.Terminal"));
        assert_eq!(parse_lsappinfo_bundle_id("    bundleID=[ NULL ]\n"), None);
    }

    #[test]
    fn resolves_own_process() {
        let mut r = Resolver::default();
        let id = r.identity(std::process::id() as i32).expect("identity for self");
        assert!(!id.name.is_empty());
    }
}
