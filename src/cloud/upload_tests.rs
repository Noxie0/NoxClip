//! A small storage on this PC that takes what the real ones take.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use super::*;
use crate::cloud::Place;
use crate::test_dir::TestDir;

#[derive(Default)]
struct Fake {
    files: BTreeMap<String, Vec<u8>>,
    parts: BTreeMap<usize, Vec<u8>>,
    /// The first line of each request.
    asked: Vec<String>,
    /// Said once instead of the right answer, to a request that begins like this.
    trouble: Vec<(&'static str, Option<&'static str>)>,
    region: &'static str,
}

impl Fake {
    fn answer(&mut self, head: &str, body: &[u8]) -> Option<Vec<u8>> {
        let what = head.lines().next().unwrap().trim_end_matches(" HTTP/1.1").to_owned();
        self.asked.push(what.clone());
        if let Some(at) = self.trouble.iter().position(|(begins, _)| what.starts_with(begins)) {
            return self.trouble.remove(at).1.map(|words| words.as_bytes().to_vec());
        }
        let say = |status: &str, more: &str, words: &str| {
            Some(format!("HTTP/1.1 {status}\r\n{more}Content-Length: {}\r\n\r\n{words}", words.len()).into_bytes())
        };
        if !head.contains(&format!("/{}/s3/aws4_request", self.region)) {
            return say("400 Bad Request", "", &format!("<Error><Code>AuthorizationHeaderMalformed</Code><Region>{}</Region></Error>", self.region));
        }
        let (verb, path) = what.split_once(' ').unwrap();
        let (key, query) = path.split_once('?').unwrap_or((path, ""));
        let part = |query: &str| query.strip_prefix("partNumber=")?.split_once('&')?.0.parse().ok();
        match (verb, query) {
            ("HEAD", _) => match self.files.get(key) {
                Some(file) => Some(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", file.len()).into_bytes()),
                None => say("404 Not Found", "", ""),
            },
            ("PUT", "") => {
                self.files.insert(key.to_owned(), body.to_vec());
                say("200 OK", "ETag: \"1\"\r\n", "")
            }
            ("PUT", query) => {
                assert!(query.ends_with("uploadId=a%2Fb%3D"), "{query}");
                let number = part(query).unwrap();
                self.parts.insert(number, body.to_vec());
                say("200 OK", &format!("ETag: \"part {number} & more\"\r\n"), "")
            }
            ("POST", "uploads=") => say("200 OK", "", "<R><UploadId>a/b=</UploadId></R>"),
            ("POST", _) => {
                let list = String::from_utf8_lossy(body);
                for number in self.parts.keys() {
                    let part = format!("<Part><PartNumber>{number}</PartNumber><ETag>\"part {number} &amp; more\"</ETag></Part>");
                    assert!(list.contains(&part), "{list}");
                }
                self.files.insert(key.to_owned(), std::mem::take(&mut self.parts).into_values().flatten().collect());
                say("200 OK", "", "<CompleteMultipartUploadResult></CompleteMultipartUploadResult>")
            }
            ("DELETE", "") => {
                self.files.remove(key);
                say("204 No Content", "", "")
            }
            ("DELETE", _) => {
                self.parts.clear();
                say("204 No Content", "", "")
            }
            _ => panic!("{what}"),
        }
    }
}

struct Here {
    fake: Arc<Mutex<Fake>>,
    storage: Storage,
    dir: TestDir,
}

impl Here {
    fn new(name: &str) -> Self {
        let fake = Arc::new(Mutex::new(Fake { region: "us-east-1", ..Default::default() }));
        let there = fake.clone();
        let port = crate::test_server::start(move |head, body| there.lock().unwrap().answer(head, body));
        let place = Place::read(&format!("http://127.0.0.1:{port}"), "clips").unwrap();
        Self { fake, storage: Storage::new(place, "id", "secret"), dir: TestDir::new(name) }
    }

    fn fake(&self) -> MutexGuard<'_, Fake> {
        self.fake.lock().unwrap()
    }

    fn upload(&mut self, bytes: &[u8], on: &mut Heard) -> Result<(), Problem> {
        let file = self.dir.join("clip.mp4");
        std::fs::write(&file, bytes).unwrap();
        self.storage.upload(&file, "Rewarp/My clip.mp4", on)
    }
}

#[derive(Default)]
struct Heard {
    at: Vec<u64>,
    parts: Vec<Option<String>>,
    stop_at: Option<u64>,
}

impl Watch for Heard {
    fn at(&mut self, bytes: u64) -> bool {
        self.at.push(bytes);
        self.stop_at.is_none_or(|stop| bytes < stop)
    }

    fn parts(&mut self, id: Option<&str>) {
        self.parts.push(id.map(str::to_owned));
    }
}

const KEY: &str = "/clips/Rewarp/My%20clip.mp4";
const SLOW_DOWN: Option<&str> = Some("HTTP/1.1 503 Slow Down\r\nContent-Length: 0\r\n\r\n");

/// Different everywhere, so that mixed up parts are noticed.
fn big(len: usize) -> Vec<u8> {
    (0..len).map(|n| (n / 7 + n / 65_536) as u8).collect()
}

#[test]
fn a_small_file_goes_at_once() {
    let mut here = Here::new("cloud-small");
    let mut heard = Heard::default();
    // Once with trouble, once cut off.
    here.fake().trouble = vec![("PUT", SLOW_DOWN), ("PUT", None)];
    here.upload(b"a clip", &mut heard).unwrap();
    assert_eq!(here.fake().files[KEY], b"a clip");
    assert_eq!(here.fake().asked, vec![format!("PUT {KEY}"); 3]);
    assert!(heard.parts.is_empty() && heard.at.last() == Some(&6));
}

#[test]
fn a_big_file_goes_in_parts() {
    let mut here = Here::new("cloud-parts");
    let mut heard = Heard::default();
    let clip = big(2 * PART as usize + 5);
    here.fake().trouble = vec![("PUT /clips/Rewarp/My%20clip.mp4?partNumber=2", SLOW_DOWN)];
    here.upload(&clip, &mut heard).unwrap();
    assert!(here.fake().files[KEY] == clip);
    let asked = here.fake().asked.iter().map(|what| what.replace(KEY, "").replace("&uploadId=a%2Fb%3D", "")).collect::<Vec<_>>();
    assert_eq!(asked, ["POST ?uploads=", "PUT ?partNumber=1", "PUT ?partNumber=2", "PUT ?partNumber=2", "PUT ?partNumber=3", "POST ?uploadId=a%2Fb%3D"]);
    assert_eq!(heard.parts, [Some("a/b=".to_owned()), None]);
    assert_eq!(heard.at.last(), Some(&(clip.len() as u64)));
    assert!(heard.at.iter().all(|at| *at <= clip.len() as u64));
}

#[test]
fn a_file_of_exactly_one_part() {
    let mut here = Here::new("cloud-exact");
    let clip = big(PART as usize);
    here.upload(&clip, &mut Heard::default()).unwrap();
    assert!(here.fake().files[KEY] == clip);
}

#[test]
fn stopping_leaves_nothing_behind() {
    let mut here = Here::new("cloud-stop");
    let mut heard = Heard { stop_at: Some(PART + 100_000), ..Default::default() };
    assert_eq!(here.upload(&big(3 * PART as usize), &mut heard), Err(Problem::Stopped));
    let fake = here.fake();
    assert!(fake.files.is_empty() && fake.parts.is_empty());
    assert_eq!(fake.asked.last(), Some(&format!("DELETE {KEY}?uploadId=a%2Fb%3D")));
    assert_eq!(heard.parts, [Some("a/b=".to_owned()), None]);
}

#[test]
fn a_no_is_no() {
    let mut here = Here::new("cloud-no");
    let no = "HTTP/1.1 403 Forbidden\r\nContent-Length: 46\r\n\r\n<Error><Code>AccessDenied</Code></Error>      ";
    here.fake().trouble = vec![("PUT", Some(no))];
    assert_eq!(here.upload(b"x", &mut Heard::default()), Err(Problem::NotAllowed));
    assert_eq!(here.fake().asked.len(), 1, "not tried again");
    assert_eq!(here.storage.upload(Path::new("X:\\nothing.mp4"), "a", &mut Heard::default()), Err(Problem::NoFile));
}

#[test]
fn the_last_yes_may_get_lost() {
    let mut here = Here::new("cloud-lost");
    let gone = "HTTP/1.1 404 Not Found\r\nContent-Length: 40\r\n\r\n<Error><Code>NoSuchUpload</Code></Error>";
    here.fake().trouble = vec![("POST /clips/Rewarp/My%20clip.mp4?uploadId", Some(gone))];
    let clip = big(PART as usize + 1);
    assert_eq!(here.upload(&clip, &mut Heard::default()), Err(Problem::Said("NoSuchUpload".into())), "it is really not there");
    // It arrived the first time, but nobody heard.
    here.fake().trouble = vec![("POST /clips/Rewarp/My%20clip.mp4?uploadId", Some(gone))];
    here.fake().files.insert(KEY.to_owned(), clip.clone());
    here.upload(&clip, &mut Heard::default()).unwrap();
}

#[test]
fn a_yes_with_an_error_in_it() {
    let mut here = Here::new("cloud-yes-no");
    let odd = "HTTP/1.1 200 OK\r\nContent-Length: 39\r\n\r\n<Error><Code>InvalidPart</Code></Error>";
    here.fake().trouble = vec![("POST /clips/Rewarp/My%20clip.mp4?uploadId", Some(odd))];
    let clip = big(PART as usize + 1);
    assert_eq!(here.upload(&clip, &mut Heard::default()), Err(Problem::Said("InvalidPart".into())));
    // This one goes away by itself.
    let hiccup = "HTTP/1.1 200 OK\r\nContent-Length: 41\r\n\r\n<Error><Code>InternalError</Code></Error>";
    here.fake().trouble = vec![("POST /clips/Rewarp/My%20clip.mp4?uploadId", Some(hiccup))];
    here.upload(&clip, &mut Heard::default()).unwrap();
    assert!(here.fake().files[KEY] == clip);
}

#[test]
fn a_link_that_would_not_open() {
    const NAME: &str = "Rewarp/My clip.mp4";
    let no = Some("HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
    let mut here = Here::new("cloud-open");
    assert_eq!(here.storage.can_open(NAME), Ok(false));
    here.upload(b"a clip", &mut Heard::default()).unwrap();
    assert_eq!(here.storage.can_open(NAME), Ok(true));
    // The first no has no words with it.
    for (words, problem) in [
        ("HTTP/1.1 403 Forbidden\r\nContent-Length: 40\r\n\r\n<Error><Code>AccessDenied</Code></Error>", Problem::Said("The file is gone, or this access key can't read files.".into())),
        ("HTTP/1.1 403 Forbidden\r\nContent-Length: 48\r\n\r\n<Error><Code>RequestTimeTooSkewed</Code></Error>", Problem::WrongClock),
        ("HTTP/1.1 403 Forbidden\r\nContent-Length: 46\r\n\r\n<Error><Code>InvalidAccessKeyId</Code></Error>", Problem::WrongKey),
    ] {
        here.fake().trouble = vec![("HEAD", no), ("GET", Some(words))];
        assert_eq!(here.storage.can_open(NAME), Err(problem));
    }
    // It may only be the size that this key can't ask for.
    here.fake().trouble = vec![("HEAD", no), ("GET", Some("HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\n\r\na"))];
    assert_eq!(here.storage.can_open(NAME), Ok(true));
}

#[test]
fn nothing_is_replaced() {
    let mut here = Here::new("cloud-names");
    let free = |name: &str| Ok(Name::Free(name.to_owned()));
    assert_eq!(here.storage.name_for("a.b/clip.mp4", 5), free("a.b/clip.mp4"));
    here.fake().files.insert("/clips/a.b/clip.mp4".to_owned(), vec![0; 5]);
    assert_eq!(here.storage.name_for("a.b/clip.mp4", 5), Ok(Name::There("a.b/clip.mp4".to_owned())), "the same clip");
    assert_eq!(here.storage.name_for("a.b/clip.mp4", 6), free("a.b/clip_2.mp4"));
    here.fake().files.insert("/clips/a.b/clip_2.mp4".to_owned(), vec![0; 7]);
    assert_eq!(here.storage.name_for("a.b/clip.mp4", 6), free("a.b/clip_3.mp4"));
    here.fake().files.insert("/clips/a.b/clip".to_owned(), vec![0; 7]);
    assert_eq!(here.storage.name_for("a.b/clip", 6), free("a.b/clip_2"));
}

#[test]
fn connecting() {
    let mut here = Here::new("cloud-check");
    // The storage says where its region is.
    here.fake().region = "eu-central-1";
    here.storage.check("My clips").unwrap();
    assert_eq!(here.storage.place().region, "eu-central-1");
    assert!(here.fake().files.is_empty(), "nothing is left there");
    assert_eq!(here.fake().asked[1..], ["PUT /clips/My%20clips/rewarp-test.txt", "HEAD /clips/My%20clips/rewarp-test.txt", "DELETE /clips/My%20clips/rewarp-test.txt"]);

    // Any web page that says yes to everything.
    let port = crate::test_server::start(|_, _| Some(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_vec()));
    let place = Place::read(&format!("http://127.0.0.1:{port}"), "clips").unwrap();
    assert_eq!(Storage::new(place, "id", "secret").check(""), Err(Problem::NotStorage));
}

#[test]
fn parts_are_big_enough() {
    const GB: u64 = 1 << 30;
    assert_eq!(part_size(0), PART);
    assert_eq!(part_size(100 * GB), PART);
    for size in [160 * GB, 200 * GB, 5000 * GB] {
        assert!(size.div_ceil(part_size(size)) < MOST_PARTS, "{size}");
    }
}

/// Against a real one. `REWARP_S3`: address, bucket, access key and secret
/// key, with spaces between them.
#[test]
#[ignore = "needs a storage"]
fn a_real_storage() {
    let words = std::env::var("REWARP_S3").unwrap();
    let [address, bucket, id, secret] = words.split(' ').collect::<Vec<_>>()[..] else { panic!("four words") };
    let place = Place::read(address, bucket).unwrap();
    assert_eq!(Storage::new(place.clone(), id, "wrong").check("Rewarp"), Err(Problem::WrongSecret));
    assert_eq!(Storage::new(place.clone(), "wrong", secret).check("Rewarp"), Err(Problem::WrongKey));
    let mut storage = Storage::new(place, id, secret);
    storage.check("Rewarp").unwrap();
    let dir = TestDir::new("cloud-real");
    for (name, len) in [("Rewarp/CS 2/Klein + ä (1).mp4", 70_000), ("Rewarp/CS 2/Groß.mp4", 2 * PART as usize + 12_345)] {
        let (file, clip) = (dir.join("clip.mp4"), big(len));
        std::fs::write(&file, &clip).unwrap();
        assert_eq!(storage.name_for(name, len as u64), Ok(Name::Free(name.to_owned())));
        let began = Instant::now();
        storage.upload(&file, name, &mut Heard::default()).unwrap();
        println!("{len} bytes in {:?}", began.elapsed());
        assert_eq!(storage.name_for(name, len as u64), Ok(Name::There(name.to_owned())));
        // The link works for anybody.
        let link = storage.link(name).unwrap();
        let (_, path) = link.split_once("://").unwrap().1.split_once('/').unwrap();
        let place = storage.place();
        let line = crate::https::Line::to(&place.server(), place.port, place.secure, true).unwrap();
        let mut end = Vec::new();
        for (from, to) in [(0, 9), (len - 10, len - 1)] {
            let range = format!("Range: bytes={from}-{to}");
            let answer = line.ask(&crate::https::Ask { verb: "GET", path: &format!("/{path}"), headers: &range, body: b"" }, &mut |_| true).unwrap();
            assert_eq!((answer.status, answer.body.as_slice()), (206, &clip[from..=to]), "{link}");
            end = answer.body;
        }
        assert_eq!(end.len(), 10);
        storage.ask("DELETE", name, "", &[], b"", &mut |_| true).unwrap();
    }
    let mut heard = Heard { stop_at: Some(PART + 100_000), ..Default::default() };
    std::fs::write(dir.join("clip.mp4"), big(3 * PART as usize)).unwrap();
    assert_eq!(storage.upload(&dir.join("clip.mp4"), "Rewarp/stopped.mp4", &mut heard), Err(Problem::Stopped));
    assert_eq!(heard.parts.len(), 2, "its parts are gone too");
}

/// What providers say to a key they do not know: the one of Amazon's examples.
#[test]
#[ignore = "uses the internet"]
fn providers_answer() {
    let ask = |address: &str| {
        let place = Place::read(address, "examplebucket").unwrap();
        Storage::new(place, "AKIAIOSFODNN7EXAMPLE", "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY").check("")
    };
    let providers = ["s3.eu-central-1.amazonaws.com", "s3.us-west-004.backblazeb2.com", "s3.wasabisys.com", "nyc3.digitaloceanspaces.com", "fsn1.your-objectstorage.com", "s3.fr-par.scw.cloud", "us-east-1.linodeobjects.com", "ewr1.vultrobjects.com", "storage.googleapis.com"];
    let answers = providers.map(|address| (address, ask(address)));
    answers.iter().for_each(|(address, answer)| println!("{address}: {answer:?}"));
    assert_eq!(answers[0].1, Err(Problem::WrongKey));
    assert_eq!(ask("example.com"), Err(Problem::NotStorage));
    assert_eq!(ask("expired.badssl.com"), Err(Problem::NotSecure));
    assert_eq!(ask("nobody.invalid"), Err(Problem::NoConnection));
}
