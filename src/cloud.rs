//! The user's own cloud storage. It is asked the way Amazon S3 is, which many
//! other providers and home servers understand too.
//!
//! Only the window uses this, for clips the user wants there; the recorder
//! never does. Nothing is sent before somebody has entered their own storage.

mod address;
mod secret;
mod sign;
mod storage;
mod upload;

pub use address::{key_for, Place, Public};
pub use secret::{forget_secret, keep_secret, secret};
pub use storage::{Problem, Storage};
pub use upload::{Name, Watch};

use crate::config::CloudSettings;

/// As long as such a link may work at most.
pub const LINK_DAYS: u32 = 7;

/// The storage in the settings, with the secret key Windows keeps for it.
/// Reads that, so not on the thread of the window.
pub fn open(settings: &CloudSettings) -> Result<Storage, Problem> {
    let secret = secret(&settings.key_id).ok_or(Problem::NoSecret)?;
    Ok(Storage::new(place(settings)?, &settings.key_id, &secret))
}

pub fn place(settings: &CloudSettings) -> Result<Place, Problem> {
    let mut place = Place::read(&settings.address, &settings.bucket)?;
    if !settings.region.is_empty() {
        place.region.clone_from(&settings.region);
    }
    Ok(place)
}

/// Where everybody can open a file, if the user said that there is such an
/// address.
pub fn public_link(settings: &CloudSettings, key: &str) -> Option<String> {
    Public::read(&settings.public_address).ok().map(|address| address.link(key))
}

/// Lets everybody open the clips in an Amazon bucket. To paste on their page.
pub fn amazon_policy(settings: &CloudSettings) -> String {
    let what = key_for(&settings.folder, "", "*".as_ref());
    format!(
        r#"{{
  "Version": "2012-10-17",
  "Statement": [
    {{
      "Sid": "NoxClip",
      "Effect": "Allow",
      "Principal": "*",
      "Action": "s3:GetObject",
      "Resource": "arn:aws:s3:::{}/{what}"
    }}
  ]
}}"#,
        settings.bucket
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_links() {
        let mut settings = CloudSettings::default();
        assert_eq!(public_link(&settings, "a/b.mp4"), None);
        for address in ["clips.example.com", "https://clips.example.com/", " https://clips.example.com "] {
            settings.public_address = address.to_owned();
            assert_eq!(public_link(&settings, "Rewarp/CS 2/a#1.mp4").as_deref(), Some("https://clips.example.com/Rewarp/CS%202/a%231.mp4"));
        }
    }
}
