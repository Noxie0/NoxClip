//! Finds a newer version on GitHub, downloads its installer, makes sure it is
//! the published file and starts it.
//!
//! What is downloaded here gets run, so nothing is taken on trust: addresses
//! must be GitHub's, and no file is started without a matching SHA-256.

use crate::config::AppConfig;
use crate::https::{self, Fail, Patience};
use crate::ipc::RECORDER_EXE;
use crate::{fork, log, self_update, win_ffi};
use serde_json::Value;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use windows::core::{w, PCWSTR};
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// The Rewarp version this program was made from; its own is `fork::version`.
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// The page of the original, for the credit.
pub const HOME_PAGE_URL: &str = "https://github.com/reqonn/Rewarp";
/// The page with all versions of NoxClip, for downloading by hand.
pub const RELEASES_PAGE_URL: &str = "https://github.com/Noxie0/NoxClip/releases";

const LATEST_RELEASE_API: &str = "https://api.github.com/repos/Noxie0/NoxClip/releases/latest";
/// The same for GitHub's own command line program.
const LATEST_RELEASE_PATH: &str = "repos/Noxie0/NoxClip/releases/latest";
/// What stands between the Rewarp version and our number in a tag.
const BUILD_MARK: &str = "-noxclip.";
const TRUSTED_HOSTS: [&str; 4] = [
    "github.com",
    "api.github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];
/// How the names of all downloaded programs begin. The recorder listens to a
/// program outside its folder only if it is called so.
const DOWNLOAD_PREFIX: &str = "Rewarp-Setup-";
/// Anything smaller is an error page or a broken download.
const MIN_INSTALLER_BYTES: usize = 100_000;
/// Others may read an open file, but not write, rename or delete it.
const FILE_SHARE_READ: u32 = 1;

const NO_INSTALLER: &str = "This release cannot be installed from here";
const NEEDS_ADMIN: &str = "Only an administrator can change the folder of NoxClip. Download the new version by hand.";

/// A published version and where to get it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag: String,
    /// The tag without its leading `v`.
    pub version: String,
    /// Its page on GitHub.
    pub page: String,
    /// The new `noxclip.exe`, which installs itself, see `self_update`. Only
    /// there together with the recorder.
    pub installer: Option<Installer>,
    pub recorder: Option<Installer>,
    pub notes: String,
}

/// A program of a release, and what its file is checked against.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Installer {
    pub url: String,
    /// 64 small hexadecimal digits.
    pub sha256: Option<String>,
    /// The address of a list of checksums, for when the release names none.
    pub checksums: Option<String>,
}

/// Whether `remote_tag` is a later version than `current`. False if either
/// can't be read, so that a strange tag never offers an update.
pub fn is_newer_version(remote_tag: &str, current: &str) -> bool {
    match (Version::parse(remote_tag), Version::parse(current)) {
        (Some(remote), Some(current)) => remote > current,
        _ => false,
    }
}

/// The same for versions of NoxClip, such as `v2.5.2-noxclip.3`. False for a
/// tag without our number: that is not a release of ours.
pub fn is_newer_build(remote_tag: &str, current: &str) -> bool {
    let parse = |text: &str| {
        let (base, build) = text.trim().split_once(BUILD_MARK)?;
        Some((Version::parse(base)?, whole_number(build)?))
    };
    match (parse(remote_tag), parse(current)) {
        (Some(remote), Some(current)) => remote > current,
        _ => false,
    }
}

/// Asks GitHub for the latest release of NoxClip; `None` if this version is up
/// to date. Blocks for some seconds.
pub fn check_latest_release() -> Result<Option<ReleaseInfo>, String> {
    let accept = "Accept: application/vnd.github+json";
    let json = match https::get(LATEST_RELEASE_API, accept, Patience { secs: 8, retries: 0 }) {
        Ok(json) => return newer_release(&json, &fork::version()),
        // GitHub says this about a private repository to anyone not logged in.
        Err(Fail::Status(404)) => {
            ask_github_cli().ok_or("NoxClip's releases are private. Log in with GitHub CLI (gh auth login).")?
        }
        Err(_) => return Err("Unable to reach GitHub Releases".to_owned()),
    };
    // Its files need a login as well, so they are left to the browser.
    let found = newer_release(&json, &fork::version())?;
    Ok(found.map(|release| ReleaseInfo { installer: None, recorder: None, ..release }))
}

fn newer_release(json: &[u8], current: &str) -> Result<Option<ReleaseInfo>, String> {
    Ok(parse_release(json)?.filter(|release| is_newer_build(&release.tag, current)))
}

/// Asks through GitHub CLI, if it is installed and logged in. The login stays
/// with that program; we only get its answer.
fn ask_github_cli() -> Option<Vec<u8>> {
    const NO_WINDOW: u32 = 0x0800_0000;
    let answer = Command::new("gh")
        .args(["api", "--hostname", "github.com", LATEST_RELEASE_PATH])
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(Stdio::null())
        .creation_flags(NO_WINDOW)
        .output()
        .ok()?;
    answer.status.success().then_some(answer.stdout)
}

/// Deletes installers of earlier updates. One that still runs can't be deleted
/// and stays until the next time.
pub fn remove_old_downloads() {
    remove_downloads_in(&updates_dir());
}

/// A new version that was downloaded and checked. Its files are held open until
/// it is started, so nobody can change them in between.
#[derive(Debug)]
pub struct CheckedInstaller {
    path: PathBuf,
    file: File,
    recorder: File,
}

/// The open file cannot be compared, and the path says enough.
impl PartialEq for CheckedInstaller {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
    }
}

impl CheckedInstaller {
    /// Starts it. It then closes and reopens NoxClip by itself, so nothing may
    /// be under way that would be lost.
    pub fn start(self) -> Result<(), String> {
        let Self { path, file, recorder } = self;
        let started = launch(&path, file);
        drop(recorder);
        if let Err(why) = &started {
            log::warn("updater", why);
            let _ = fs::remove_file(&path);
            let _ = fs::remove_file(self_update::recorder_beside(&path));
        }
        started
    }
}

/// Downloads the programs of `info` and checks them. Blocks until that is done.
pub fn download_installer(info: &ReleaseInfo) -> Result<CheckedInstaller, String> {
    let by_hand = match &info.installer {
        None => Some(NO_INSTALLER),
        Some(_) if needs_admin(&own_folder()) => Some(NEEDS_ADMIN),
        Some(_) => None,
    };
    if let Some(why) = by_hand {
        open_url(page_or_default(Some(&info.page)));
        return Err(why.to_owned());
    }
    let result = install(info, &updates_dir());
    if let Err(why) = &result {
        log::warn("updater", why);
    }
    result
}

/// Opens a web page in the default browser; anything but a plain `https`
/// address is ignored, since Windows would also start programs this way.
pub fn open_url(url: &str) {
    let url = url.trim();
    if !is_plain_https(url) {
        return;
    }
    // A quote is not valid in an address and could end the argument in the
    // browser's command line. Encoded it means the same.
    let wide = win_ffi::to_wide_null(&url.replace('"', "%22"));
    // SAFETY: `wide` ends with a zero and outlives the call; the other
    // pointers are constants or null, which the function allows.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Orders like the versions do: a preview is older than the finished version.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version {
    numbers: [u64; 3],
    is_finished: bool,
}

impl Version {
    fn parse(text: &str) -> Option<Self> {
        let text = text.trim().trim_start_matches(['v', 'V']);
        let text = text.split('+').next()?;
        let (number, is_finished) = match text.split_once('-') {
            Some((number, _preview)) => (number, false),
            None => (text, true),
        };
        let parts: Vec<&str> = number.split('.').collect();
        let values = parts
            .iter()
            .map(|part| whole_number(part))
            .collect::<Option<Vec<u64>>>()?;
        let numbers = match (parts.as_slice(), values.as_slice()) {
            // Tags once were written like 1.04 for what is 1.0.4.
            ([_, second], [major, last]) if second.len() > 1 && second.starts_with('0') => {
                [*major, 0, *last]
            }
            _ => std::array::from_fn(|i| values.get(i).copied().unwrap_or(0)),
        };
        Some(Self {
            numbers,
            is_finished,
        })
    }
}

/// Stricter than `parse` alone, which also takes a sign.
fn whole_number(text: &str) -> Option<u64> {
    text.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| text.parse().ok())?
}

fn is_plain_https(url: &str) -> bool {
    url.strip_prefix("https://")
        .is_some_and(|rest| !rest.is_empty())
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Whether an address is one of GitHub's own.
fn is_trusted(url: &str) -> bool {
    if !is_plain_https(url) {
        return false;
    }
    let rest = url.strip_prefix("https://").unwrap_or_default();
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // An `@` (`https://github.com@evil.example`) needs no check of its own:
    // with one, neither the name nor the port can fit.
    let name = match host.split_once(':') {
        Some((_, port)) if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) => {
            return false
        }
        Some((name, _)) => name,
        None => host,
    };
    TRUSTED_HOSTS
        .iter()
        .any(|trusted| trusted.eq_ignore_ascii_case(name))
}

fn page_or_default(url: Option<&str>) -> &str {
    url.filter(|url| is_trusted(url))
        .unwrap_or(RELEASES_PAGE_URL)
}

/// Reads GitHub's answer; `None` if it doesn't describe a release.
fn parse_release(json: &[u8]) -> Result<Option<ReleaseInfo>, String> {
    let release: Value =
        serde_json::from_slice(json).map_err(|why| format!("Invalid release JSON: {why}"))?;
    let Some(tag) = release["tag_name"].as_str() else {
        return Ok(None);
    };
    let assets = trusted_assets(&release["assets"]);
    let program = |name: &str| {
        find_named(&assets, name).map(|asset| Installer {
            url: asset.url.to_owned(),
            sha256: asset.digest.and_then(sha256_from_digest),
            checksums: find_checksum_list(&assets, asset.name),
        })
    };
    // One without the other would leave two versions that do not fit.
    let (installer, recorder) = program(self_update::APP_EXE).zip(program(RECORDER_EXE)).unzip();
    Ok(Some(ReleaseInfo {
        tag: tag.to_owned(),
        version: tag.trim_start_matches(['v', 'V']).to_owned(),
        page: page_or_default(release["html_url"].as_str()).to_owned(),
        installer,
        recorder,
        notes: release["body"].as_str().unwrap_or_default().to_owned(),
    }))
}

/// A file of a release.
struct Asset<'a> {
    name: &'a str,
    url: &'a str,
    digest: Option<&'a str>,
}

fn trusted_assets(list: &Value) -> Vec<Asset<'_>> {
    let assets = list.as_array().into_iter().flatten().filter_map(|asset| {
        Some(Asset {
            name: asset["name"].as_str()?,
            url: asset["browser_download_url"].as_str()?,
            digest: asset["digest"].as_str(),
        })
    });
    assets.filter(|asset| is_trusted(asset.url)).collect()
}

fn find_named<'a, 'b>(assets: &'b [Asset<'a>], name: &str) -> Option<&'b Asset<'a>> {
    assets
        .iter()
        .find(|asset| asset.name.eq_ignore_ascii_case(name))
}

fn find_checksum_list(assets: &[Asset], installer: &str) -> Option<String> {
    let own = format!("{installer}.sha256");
    [own.as_str(), "checksums.txt", "sha256sums.txt"]
        .iter()
        .find_map(|name| find_named(assets, name))
        .map(|asset| asset.url.to_owned())
}

/// A checksum of 64 hexadecimal digits, in small letters.
fn sha256_text(text: &str) -> Option<String> {
    let is_valid = text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit());
    is_valid.then(|| text.to_ascii_lowercase())
}

/// GitHub writes `sha256:<checksum>`.
fn sha256_from_digest(digest: &str) -> Option<String> {
    let digest = digest.trim();
    match digest.split_once(':') {
        Some((kind, checksum)) if kind.eq_ignore_ascii_case("sha256") => sha256_text(checksum),
        Some(_) => None,
        None => sha256_text(digest),
    }
}

/// The checksum of `file` in a list with lines like `<checksum> *<name>`. A
/// line without a name counts for any file.
fn checksum_in_list(list: &str, file: &str) -> Option<String> {
    // Some editors and PowerShell begin a text file with this mark.
    list.trim_start_matches('\u{feff}')
        .lines()
        .find_map(|line| {
            let line = line.trim();
            let (checksum, name) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            let checksum = sha256_text(checksum)?;
            let name = name.trim_start();
            let is_match = name.is_empty()
                || name
                    .strip_prefix('*')
                    .unwrap_or(name)
                    .eq_ignore_ascii_case(file);
            is_match.then_some(checksum)
        })
}

/// The last part of an address's path.
fn file_name_in(url: &str) -> &str {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    path.rsplit('/').next().unwrap_or_default()
}

fn updates_dir() -> PathBuf {
    AppConfig::app_data_dir().join("updates")
}

fn remove_downloads_in(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let is_download = entry
            .file_name()
            .to_string_lossy()
            .starts_with(DOWNLOAD_PREFIX);
        if is_download && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// The version comes from the network: only harmless characters may get into
/// a file name, above all no folder separators.
fn download_name(version: &str) -> String {
    let is_safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    let version: String = version
        .chars()
        .map(|c| if is_safe(c) { c } else { '_' })
        .collect();
    format!("{DOWNLOAD_PREFIX}{version}-{}.exe", std::process::id())
}

/// Downloads both programs into `folder` and checks them; on any error the
/// files go.
fn install(info: &ReleaseInfo, folder: &Path) -> Result<CheckedInstaller, String> {
    let (app, recorder) = info.installer.as_ref().zip(info.recorder.as_ref()).ok_or(NO_INSTALLER)?;
    if !is_trusted(&app.url) || !is_trusted(&recorder.url) {
        return Err("Untrusted installer download URL".to_owned());
    }
    let path = folder.join(download_name(&info.version));
    let beside = self_update::recorder_beside(&path);
    let file = fetch(app, &path)?;
    match fetch(recorder, &beside) {
        Ok(recorder) => Ok(CheckedInstaller { path, file, recorder }),
        Err(why) => {
            drop(file);
            let _ = fs::remove_file(&path);
            Err(why)
        }
    }
}

/// The new `noxclip.exe` and the recorder of a release, checked. Blocks until
/// both are here. For Setup, which puts them in place itself.
pub fn fetch_programs(info: &ReleaseInfo) -> Result<(Vec<u8>, Vec<u8>), String> {
    let folder = std::env::temp_dir().join(format!("NoxClip-Setup-{}", std::process::id()));
    let result = install(info, &folder).and_then(|mut checked| {
        // From the files that were checked and are still held open.
        let read = |file: &mut File| {
            let mut data = Vec::new();
            std::io::Seek::rewind(file).and_then(|()| file.read_to_end(&mut data)).map_err(|why| format!("Downloaded file unreadable: {why}"))?;
            Ok::<_, String>(data)
        };
        Ok((read(&mut checked.file)?, read(&mut checked.recorder)?))
    });
    let _ = fs::remove_dir_all(&folder);
    result
}

fn fetch(program: &Installer, to: &Path) -> Result<File, String> {
    let result = download(&program.url, to).and_then(|()| open_checked(to, program, fetch_checksum_list));
    if result.is_err() {
        let _ = fs::remove_file(to);
    }
    result
}

/// A slow connection may take as long as it needs. One that stands still is
/// noticed after a minute.
///
/// Redirects are not held to the trusted hosts, as GitHub moves its downloads
/// now and then; the checksum decides about the installer.
const DOWNLOAD: Patience = Patience { secs: 6 * 3600, retries: 3 };

fn download(url: &str, file: &Path) -> Result<(), String> {
    let failed = |why: String| {
        format!("Installer download failed. {why}")
            .trim_end()
            .to_owned()
    };
    fs::create_dir_all(file.parent().unwrap_or(Path::new(""))).map_err(|why| failed(why.to_string()))?;
    // Removed rather than overwritten, in case it is a link to elsewhere.
    let _ = fs::remove_file(file);
    https::download(url, file, DOWNLOAD).map_err(|why| failed(why.to_string()))
}

/// Fetches a file that has to have this fingerprint. It gets its name only
/// then.
pub fn download_checked(url: &str, to: &Path, sha: &str) -> Result<(), String> {
    let folder = to.parent().ok_or("no folder")?;
    fs::create_dir_all(folder).map_err(|why| why.to_string())?;
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let part = format!("{name}.{}.part", std::process::id());
    let unfinished = folder.join(&part);
    let checked = https::download(url, &unfinished, DOWNLOAD).map_err(|why| why.to_string()).and_then(|()| {
        let data = fs::read(&unfinished).map_err(|why| why.to_string())?;
        let same = sha256(&data)? == sha;
        if same { Ok(()) } else { Err(format!("{name} is not the file it should be")) }
    });
    let done = checked.and_then(|()| fs::rename(&unfinished, to).map_err(|why| why.to_string()));
    if done.is_err() {
        let _ = fs::remove_file(&unfinished);
    }
    done
}

fn fetch_checksum_list(url: &str) -> Option<String> {
    if !is_trusted(url) {
        return None;
    }
    let list = https::get(url, "", Patience { secs: 15, retries: 3 }).ok()?;
    Some(String::from_utf8_lossy(&list).into_owned())
}

/// Checks the file at `path` and returns it still open. As long as the handle
/// lives nobody can change or replace the file, so what was checked is what
/// gets started. `fetch_list` gets the checksum list from its address.
fn open_checked(
    path: &Path,
    installer: &Installer,
    fetch_list: impl FnOnce(&str) -> Option<String>,
) -> Result<File, String> {
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .map_err(|why| format!("Downloaded file missing: {why}"))?;
    let mut data = Vec::new();
    file.read_to_end(&mut data)
        .map_err(|why| format!("Downloaded file unreadable: {why}"))?;
    if data.len() < MIN_INSTALLER_BYTES {
        return Err("Downloaded installer is incomplete".to_owned());
    }
    if !data.starts_with(b"MZ") {
        return Err("Downloaded file is not a valid Windows executable".to_owned());
    }
    let expected = expected_sha256(installer, fetch_list)?;
    if sha256(&data)? != expected {
        let why = "Installer SHA-256 verification failed (corrupted or tampered download)";
        return Err(why.to_owned());
    }
    Ok(file)
}

fn expected_sha256(
    installer: &Installer,
    fetch_list: impl FnOnce(&str) -> Option<String>,
) -> Result<String, String> {
    if let Some(checksum) = installer.sha256.as_deref().and_then(sha256_text) {
        return Ok(checksum);
    }
    let list_url = installer
        .checksums
        .as_deref()
        .ok_or("Release has no SHA-256 checksum; download it from the Releases page.")?;
    let list = fetch_list(list_url).ok_or("Failed to download release checksum file")?;
    checksum_in_list(&list, file_name_in(&installer.url))
        .ok_or_else(|| "No matching SHA-256 entry in release checksum file".to_owned())
}

/// SHA-256 in small hexadecimal digits, computed by Windows.
fn sha256(data: &[u8]) -> Result<String, String> {
    // The binding panics for lengths that don't fit into 32 bits.
    if u32::try_from(data.len()).is_err() {
        return Err("SHA-256: file too large".to_owned());
    }
    let mut hash = [0u8; 32];
    // SAFETY: the algorithm handle is a constant of Windows 10 and later that
    // needs no opening or closing; both slices are valid for the whole call,
    // and `hash` has exactly the length of a SHA-256.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash) };
    status.ok().map_err(|why| format!("SHA-256: {why}"))?;
    Ok(hash.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Starts the checked program for the folder this one runs from.
/// `checked` is only let go once Windows has loaded the file.
fn launch(path: &Path, checked: File) -> Result<(), String> {
    let failed = |why: std::io::Error| format!("Failed to launch installer: {why}");
    let folder = own_folder();
    Command::new(path)
        .args([OsStr::new(self_update::ARG), folder.as_os_str()])
        .spawn()
        .map_err(failed)?;
    drop(checked);
    Ok(())
}

/// Where this program runs from.
fn own_folder() -> PathBuf {
    let program = std::env::current_exe().unwrap_or_default();
    program.parent().unwrap_or(Path::new("")).to_owned()
}

/// Whether only an administrator may change files in the folder, as under
/// Program Files.
pub fn needs_admin(folder: &Path) -> bool {
    const DELETE_ON_CLOSE: u32 = 0x0400_0000;
    let probe = folder.join(format!("rewarp-{}.tmp", std::process::id()));
    let made = OpenOptions::new().write(true).create_new(true).custom_flags(DELETE_ON_CLOSE).open(probe);
    made.is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
}

#[cfg(test)]
mod tests;
