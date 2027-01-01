//! Where the storage is, from what people type or copy from the page of their
//! provider.

use std::net::Ipv4Addr;
use std::path::Path;

use super::sign::encode;
use super::Problem;
use crate::https::{Answer, Ask, Fail, Line};

/// A bucket on a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// Over https. Only in one's own network it may be without.
    pub secure: bool,
    /// Without the bucket.
    pub host: String,
    pub port: u16,
    /// What some have in front of the bucket, such as `/storage/v1/s3`.
    pub base: String,
    /// Part of the signature. A guess at first; the storage says when it is wrong.
    pub region: String,
    pub bucket: String,
}

/// Providers whose servers may have the name of the bucket in front.
const PROVIDERS: [&str; 9] = [
    ".amazonaws.com",
    ".backblazeb2.com",
    ".cloudflarestorage.com",
    ".digitaloceanspaces.com",
    ".linodeobjects.com",
    ".scw.cloud",
    ".vultrobjects.com",
    ".wasabisys.com",
    ".your-objectstorage.com",
];

/// Those that take it nowhere else, or soon will.
const ONLY_IN_HOST: [&str; 4] = [".amazonaws.com", ".amazonaws.com.cn", ".aliyuncs.com", ".myqcloud.com"];

fn is_one_of(host: &str, ends: &[&str]) -> bool {
    ends.iter().any(|end| host.ends_with(end))
}

/// Only letters and digits, and these signs.
fn plain(text: &str, more: &str) -> bool {
    text.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c))
}

/// What an address consists of.
struct Parts {
    secure: bool,
    host: String,
    port: u16,
    /// Begins with a slash, or is empty.
    path: String,
}

impl Parts {
    fn read(address: &str) -> Result<Self, Problem> {
        let (scheme, rest) = address.trim().split_once("://").map_or((None, address.trim()), |(scheme, rest)| (Some(scheme.to_ascii_lowercase()), rest));
        if !matches!(scheme.as_deref(), None | Some("https" | "http")) {
            return Err(Problem::Address);
        }
        let (server, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let (host, port) = match server.split_once(':') {
            Some((host, port)) => (host, Some(port.parse::<u16>().ok().filter(|port| *port > 0).ok_or(Problem::Address)?)),
            None => (server, None),
        };
        let mut host = host.trim_end_matches('.').to_ascii_lowercase();
        // Only the number of an account at Cloudflare.
        if host.len() == 32 && host.chars().all(|c| c.is_ascii_hexdigit()) {
            host.push_str(".r2.cloudflarestorage.com");
        }
        if host.is_empty() || !plain(&host, ".-") || host.starts_with(['.', '-']) || !plain(path, "/-._~") {
            return Err(Problem::Address);
        }
        let secure = !is_near(&host) || scheme.as_deref() == Some("https") || port == Some(443);
        Ok(Self { secure, port: port.unwrap_or(if secure { 443 } else { 80 }), host, path: path.trim_end_matches('/').to_owned() })
    }

    fn server(&self) -> String {
        let scheme = if self.secure { "https" } else { "http" };
        format!("{scheme}://{}{}", self.host, port_text(self.secure, self.port))
    }
}

/// Nothing for the usual one.
fn port_text(secure: bool, port: u16) -> String {
    if port == if secure { 443 } else { 80 } { String::new() } else { format!(":{port}") }
}

/// Where everybody can open the files of a bucket.
pub struct Public(Parts);

impl Public {
    pub fn read(address: &str) -> Result<Self, Problem> {
        Parts::read(address).map(Self)
    }

    pub fn address(&self) -> String {
        self.0.server() + &self.0.path
    }

    pub fn link(&self, key: &str) -> String {
        self.0.server() + &self.path(key)
    }

    fn path(&self, key: &str) -> String {
        format!("{}/{}", self.0.path, encode(key, true))
    }

    /// What is there, without saying who asks.
    pub(super) fn get(&self, key: &str) -> Result<Answer, Fail> {
        let Parts { secure, host, port, .. } = &self.0;
        let line = Line::to(host, *port, *secure, is_near(host))?;
        line.ask(&Ask { verb: "GET", path: &self.path(key), headers: "", body: b"" }, &mut |_| true)
    }
}

impl Place {
    /// `bucket` may be empty when the address has it.
    pub fn read(address: &str, bucket: &str) -> Result<Self, Problem> {
        let Parts { secure, mut host, port, path } = Parts::read(address)?;
        let mut folders: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        let mut bucket = bucket.trim().trim_matches('/').to_owned();
        if folders.last().is_some_and(|last| *last == bucket) || folders.len() == 1 {
            let last = folders.pop().unwrap_or_default();
            if bucket.is_empty() {
                last.clone_into(&mut bucket);
            }
        }
        if is_one_of(&host, &PROVIDERS) {
            let in_front = host.split_once(".s3.").map(|(name, _)| name.to_owned());
            if let Some(name) = in_front.or_else(|| Some(bucket.clone())).filter(|name| !name.is_empty()) {
                if let Some(rest) = host.strip_prefix(&format!("{}.", name.to_ascii_lowercase())) {
                    host = rest.to_owned();
                    if bucket.is_empty() {
                        bucket = name;
                    }
                }
            }
        }
        if bucket.is_empty() || !plain(&bucket, ".-_") {
            return Err(Problem::Bucket);
        }

        Ok(Self {
            secure,
            port,
            base: folders.iter().map(|part| format!("/{part}")).collect(),
            region: region_of(&host).to_owned(),
            host,
            bucket,
        })
    }

    /// To be read again by [`Self::read`].
    pub fn address(&self) -> String {
        let scheme = if self.secure { "https" } else { "http" };
        format!("{scheme}://{}{}{}", self.host, self.port_text(), self.base)
    }

    /// Tells one storage from another.
    pub fn id(&self) -> String {
        format!("{}{}{}/{}", self.host, self.port_text(), self.base, self.bucket)
    }

    /// Where everybody can open its files once the bucket is public, as far as
    /// that can be told from here.
    pub fn public_address(&self) -> Option<String> {
        if self.host.ends_with(".cloudflarestorage.com") {
            return None;
        }
        if self.host.ends_with(".backblazeb2.com") {
            return Some(format!("https://{}.{}", self.bucket, self.host));
        }
        Some(self.url("").trim_end_matches('/').to_owned())
    }

    fn port_text(&self) -> String {
        port_text(self.secure, self.port)
    }

    /// In one's own network.
    pub fn is_near(&self) -> bool {
        is_near(&self.host)
    }

    /// A name with dots does not go with a certificate.
    fn bucket_in_host(&self) -> bool {
        is_one_of(&self.host, &ONLY_IN_HOST) && !self.bucket.contains('.')
    }

    /// The server to connect to.
    pub(super) fn server(&self) -> String {
        if self.bucket_in_host() { format!("{}.{}", self.bucket, self.host) } else { self.host.clone() }
    }

    /// As it is in the header `Host`.
    pub(super) fn host_line(&self) -> String {
        self.server() + &self.port_text()
    }

    pub(super) fn path(&self, key: &str) -> String {
        let bucket = if self.bucket_in_host() { String::new() } else { format!("/{}", encode(&self.bucket, false)) };
        format!("{}{bucket}/{}", self.base, encode(key, true))
    }

    /// A link to a file, without what lets others open it.
    pub(super) fn url(&self, key: &str) -> String {
        let scheme = if self.secure { "https" } else { "http" };
        format!("{scheme}://{}{}", self.host_line(), self.path(key))
    }

    /// The bucket is in this region. False if that is no news, or no region.
    pub(super) fn move_to(&mut self, region: &str) -> bool {
        let fine = (1..=40).contains(&region.len()) && region.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !fine || region == self.region {
            return false;
        }
        region.clone_into(&mut self.region);
        // Each region of Amazon has a server of its own.
        for end in [".amazonaws.com", ".amazonaws.com.cn"] {
            if self.host.ends_with(end) {
                self.host = format!("s3.{region}{end}");
            }
        }
        true
    }
}

/// Whether a server is in one's own network, going by its name.
fn is_near(host: &str) -> bool {
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        let [a, b, ..] = ip.octets();
        // The last one is what Tailscale and the like give out.
        return ip.is_private() || ip.is_loopback() || ip.is_link_local() || (a == 100 && b & 0xc0 == 64);
    }
    !host.contains('.') || is_one_of(host, &[".local", ".lan", ".home", ".internal", ".home.arpa"])
}

fn region_of(host: &str) -> &str {
    if is_near(host) {
        return "us-east-1";
    }
    if host.ends_with(".r2.cloudflarestorage.com") || host == "storage.googleapis.com" {
        return "auto";
    }
    match host.split('.').collect::<Vec<_>>().as_slice() {
        ["s3", "dualstack", region, _, _, ..]
        | ["s3", region, _, _, ..]
        | [region, "digitaloceanspaces" | "linodeobjects" | "vultrobjects" | "your-objectstorage", _] => *region,
        _ => "us-east-1",
    }
}

/// What a clip is called in the storage: in the folder of the user, and in one
/// for its game.
pub fn key_for(folder: &str, game: &str, file: &Path) -> String {
    let game = if game.trim().is_empty() { String::new() } else { crate::library::sanitize_filename(game) };
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let parts = folder.split(['/', '\\']).chain([game.as_str(), &*name]).map(str::trim);
    parts.filter(|part| !matches!(*part, "" | "." | "..")).collect::<Vec<_>>().join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(address: &str, bucket: &str) -> (String, String, String) {
        let place = Place::read(address, bucket).unwrap_or_else(|why| panic!("{address}: {why:?}"));
        assert_eq!(Place::read(&place.address(), &place.bucket), Ok(place.clone()), "{address} is read again");
        (place.address(), place.region, place.bucket)
    }

    fn want(address: &str, region: &str, bucket: &str) -> (String, String, String) {
        (address.to_owned(), region.to_owned(), bucket.to_owned())
    }

    #[test]
    fn addresses_of_providers() {
        for (typed, bucket, address, region) in [
            ("s3.amazonaws.com", "clips", "https://s3.amazonaws.com", "us-east-1"),
            ("https://s3.eu-central-1.amazonaws.com/", "clips", "https://s3.eu-central-1.amazonaws.com", "eu-central-1"),
            ("s3.dualstack.eu-west-1.amazonaws.com", "clips", "https://s3.dualstack.eu-west-1.amazonaws.com", "eu-west-1"),
            ("https://1a2b.r2.cloudflarestorage.com", "clips", "https://1a2b.r2.cloudflarestorage.com", "auto"),
            ("https://1a2b.eu.r2.cloudflarestorage.com", "clips", "https://1a2b.eu.r2.cloudflarestorage.com", "auto"),
            ("0123456789ABCDEF0123456789abcdef", "clips", "https://0123456789abcdef0123456789abcdef.r2.cloudflarestorage.com", "auto"),
            ("s3.us-west-004.backblazeb2.com", "clips", "https://s3.us-west-004.backblazeb2.com", "us-west-004"),
            ("s3.wasabisys.com", "clips", "https://s3.wasabisys.com", "us-east-1"),
            ("s3.eu-central-2.wasabisys.com", "clips", "https://s3.eu-central-2.wasabisys.com", "eu-central-2"),
            ("https://nyc3.digitaloceanspaces.com", "clips", "https://nyc3.digitaloceanspaces.com", "nyc3"),
            ("fsn1.your-objectstorage.com", "clips", "https://fsn1.your-objectstorage.com", "fsn1"),
            ("storage.googleapis.com", "clips", "https://storage.googleapis.com", "auto"),
            ("s3.fr-par.scw.cloud", "clips", "https://s3.fr-par.scw.cloud", "fr-par"),
            ("https://x1.supabase.co/storage/v1/s3", "clips", "https://x1.supabase.co/storage/v1/s3", "us-east-1"),
        ] {
            assert_eq!(read(typed, bucket), want(address, region, bucket), "{typed}");
        }
    }

    #[test]
    fn the_bucket_may_be_in_the_address() {
        let amazon = want("https://s3.eu-central-1.amazonaws.com", "eu-central-1", "my-clips");
        assert_eq!(read("https://my-clips.s3.eu-central-1.amazonaws.com", ""), amazon);
        assert_eq!(read("https://my-clips.s3.eu-central-1.amazonaws.com/", " my-clips "), amazon);
        assert_eq!(read("https://s3.eu-central-1.amazonaws.com/my-clips", ""), amazon);
        let cloudflare = want("https://1a2b.r2.cloudflarestorage.com", "auto", "clips");
        assert_eq!(read("https://1a2b.r2.cloudflarestorage.com/clips", ""), cloudflare);
        assert_eq!(read("https://1a2b.r2.cloudflarestorage.com/clips", "clips"), cloudflare);
        assert_eq!(read("https://1a2b.r2.cloudflarestorage.com/other", "clips"), cloudflare, "what was typed counts");
        assert_eq!(read("https://clips.nyc3.digitaloceanspaces.com", "clips"), want("https://nyc3.digitaloceanspaces.com", "nyc3", "clips"));
        // The server of somebody's own is not a bucket.
        assert_eq!(read("https://clips.example.com", "clips"), want("https://clips.example.com", "us-east-1", "clips"));
    }

    #[test]
    fn http_only_at_home() {
        for (typed, address) in [
            ("http://192.168.1.20:9000", "http://192.168.1.20:9000"),
            ("192.168.1.20:9000", "http://192.168.1.20:9000"),
            ("https://nas.lan:9000", "https://nas.lan:9000"),
            ("nas", "http://nas"),
            ("http://127.0.0.1:8080", "http://127.0.0.1:8080"),
            ("http://100.101.1.2:9000", "http://100.101.1.2:9000"),
            // Out there everything is encrypted.
            ("http://minio.example.com:9000", "https://minio.example.com:9000"),
            ("http://8.8.8.8", "https://8.8.8.8"),
        ] {
            assert_eq!(read(typed, "clips").0, address, "{typed}");
        }
    }

    #[test]
    fn what_is_no_address() {
        for wrong in ["", "  ", "ftp://a.com", "https://", "https://a@b.com", "https://a.com:99999", "https://a.com:0", "https://a b.com", "https://a.com/x?y=1", "https://a.com\\@b.com", "s3://clips", "-a.com"] {
            assert_eq!(Place::read(wrong, "clips"), Err(Problem::Address), "{wrong}");
        }
        for wrong in ["", "a b", "a/b", "ä", "a?b"] {
            assert_eq!(Place::read("s3.amazonaws.com", wrong), Err(Problem::Bucket), "{wrong}");
        }
    }

    #[test]
    fn where_a_file_is() {
        let amazon = Place::read("s3.eu-west-1.amazonaws.com", "clips").unwrap();
        assert_eq!(amazon.url("Rewarp/CS 2/ä+1.mp4"), "https://clips.s3.eu-west-1.amazonaws.com/Rewarp/CS%202/%C3%A4%2B1.mp4");
        let dots = Place::read("s3.eu-west-1.amazonaws.com", "my.clips").unwrap();
        assert_eq!(dots.url("a.mp4"), "https://s3.eu-west-1.amazonaws.com/my.clips/a.mp4");
        let home = Place::read("192.168.1.20:9000", "clips").unwrap();
        assert_eq!(home.url("a.mp4"), "http://192.168.1.20:9000/clips/a.mp4");
        let based = Place::read("https://x1.supabase.co/storage/v1/s3", "clips").unwrap();
        assert_eq!(based.url("a.mp4"), "https://x1.supabase.co/storage/v1/s3/clips/a.mp4");
    }

    #[test]
    fn a_bucket_elsewhere_is_found() {
        let mut amazon = Place::read("s3.amazonaws.com", "clips").unwrap();
        assert!(amazon.move_to("eu-central-1"));
        assert_eq!((amazon.host.as_str(), amazon.region.as_str()), ("s3.eu-central-1.amazonaws.com", "eu-central-1"));
        assert!(!amazon.move_to("eu-central-1"), "it is there already");
        let mut own = Place::read("https://minio.example.com", "clips").unwrap();
        assert!(own.move_to("garage"));
        assert_eq!((own.host.as_str(), own.region.as_str()), ("minio.example.com", "garage"));
        for wrong in ["", "evil.com", "a/b", &"x".repeat(41)] {
            assert!(!amazon.move_to(wrong), "{wrong}");
        }
        assert_eq!(amazon.host, "s3.eu-central-1.amazonaws.com");
    }

    #[test]
    fn names_of_clips() {
        let file = Path::new(r"D:\Clips\Valorant\Ace_2026-12-29.mp4");
        assert_eq!(key_for("Rewarp", "Valorant", file), "Rewarp/Valorant/Ace_2026-12-29.mp4");
        assert_eq!(key_for(" /My clips\\2026/ ", "Half-Life: Alyx", file), "My clips/2026/Half-Life_ Alyx/Ace_2026-12-29.mp4");
        assert_eq!(key_for("", "", file), "Ace_2026-12-29.mp4");
        assert_eq!(key_for("../..", "", file), "Ace_2026-12-29.mp4");
    }
}
