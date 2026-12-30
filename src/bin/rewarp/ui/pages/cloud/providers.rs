//! What to do at each provider to get a storage, and links that never expire,
//! in a few short steps. Names of buttons are as they are on their pages, which
//! are only in English.

/// The free amounts and names were looked up in December 2026.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Provider {
    #[default]
    Cloudflare,
    Backblaze,
    Amazon,
    Other,
}

/// What has to be typed or pasted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Bucket,
    Endpoint,
    KeyId,
    Secret,
    /// Where everybody can open the files.
    Public,
}

/// What the button of a step does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Does {
    Open(&'static str),
    /// Copies what an Amazon bucket needs for everybody to open its files.
    CopyPolicy,
}

pub struct Step {
    pub title: &'static str,
    /// Short enough for one line. Names of buttons are between stars.
    pub text: &'static str,
    pub button: Option<(&'static str, Does)>,
    /// Empty: only something to do.
    pub fields: &'static [Field],
}

const KEYS: &[Field] = &[Field::KeyId, Field::Secret];

const CLOUDFLARE: [Step; 3] = [
    Step {
        title: "Create a bucket",
        text: "Press *Create bucket* and give it a name.",
        button: Some(("Open Cloudflare", Does::Open("https://dash.cloudflare.com/?to=/:account/r2/overview"))),
        fields: &[Field::Bucket],
    },
    Step {
        title: "Create a key",
        text: "Press *Manage* next to *API Tokens*, then *Create Account API token*. Choose *Object Read & Write*.",
        button: None,
        fields: KEYS,
    },
    Step {
        title: "Copy the endpoint",
        text: "It's at the bottom of the page with your keys.",
        button: None,
        fields: &[Field::Endpoint],
    },
];

const BACKBLAZE: [Step; 3] = [
    Step {
        title: "Create a bucket",
        text: "Press *Create a Bucket* and give it a name. Leave it on *Private*.",
        button: Some(("Open Backblaze", Does::Open("https://secure.backblaze.com/b2_buckets.htm"))),
        fields: &[Field::Bucket],
    },
    Step {
        title: "Copy the endpoint",
        text: "It's in the list with your bucket, called *Endpoint*.",
        button: None,
        fields: &[Field::Endpoint],
    },
    Step {
        title: "Create a key",
        text: "Press *Add a New Application Key*. Leave it on *Read and Write*.",
        button: Some(("Open Backblaze", Does::Open("https://secure.backblaze.com/app_keys.htm"))),
        fields: KEYS,
    },
];

const AMAZON: [Step; 3] = [
    Step {
        title: "Create a bucket",
        text: "Press *Create bucket* and give it a name. Leave the rest as it is.",
        button: Some(("Open Amazon S3", Does::Open("https://console.aws.amazon.com/s3/"))),
        fields: &[Field::Bucket],
    },
    Step {
        title: "Create a user",
        text: "Press *Create user* and add the policy *AmazonS3FullAccess*.",
        button: Some(("Open Amazon IAM", Does::Open("https://console.aws.amazon.com/iam/home#/users"))),
        fields: &[],
    },
    Step {
        title: "Create a key",
        text: "Open the user, then *Security credentials*. Press *Create access key*.",
        button: None,
        fields: KEYS,
    },
];

const OTHER: [Step; 3] = [
    Step {
        title: "Create a bucket",
        text: "At your provider or on your own server.",
        button: None,
        fields: &[Field::Bucket],
    },
    Step {
        title: "Create a key",
        text: "It has to read and write in this bucket.",
        button: None,
        fields: KEYS,
    },
    Step {
        title: "Copy the endpoint",
        text: "The address of the storage for S3 apps.",
        button: None,
        fields: &[Field::Endpoint],
    },
];

const OWN_DOMAIN: Step = Step {
    title: "Check the address",
    text: "Leave it as it is, unless you use your own domain.",
    button: None,
    fields: &[Field::Public],
};

const CLOUDFLARE_LINKS: [Step; 3] = [
    Step {
        title: "Open your bucket",
        text: "Click your bucket, then *Settings*.",
        button: Some(("Open Cloudflare", Does::Open("https://dash.cloudflare.com/?to=/:account/r2/overview"))),
        fields: &[],
    },
    Step {
        title: "Make it public",
        text: "Press *Enable* next to *Public Development URL* and type *allow*.",
        button: None,
        fields: &[],
    },
    Step {
        title: "Copy the address",
        text: "It's next to *Public Development URL* now.",
        button: None,
        fields: &[Field::Public],
    },
];

const BACKBLAZE_LINKS: [Step; 2] = [
    Step {
        title: "Make your bucket public",
        text: "Press *Bucket Settings*, choose *Public* and press *Update Bucket*.",
        button: Some(("Open Backblaze", Does::Open("https://secure.backblaze.com/b2_buckets.htm"))),
        fields: &[],
    },
    OWN_DOMAIN,
];

const AMAZON_LINKS: [Step; 3] = [
    Step {
        title: "Allow public access",
        text: "Open your bucket, then *Permissions*. Turn off *Block all public access*.",
        button: Some(("Open Amazon S3", Does::Open("https://console.aws.amazon.com/s3/"))),
        fields: &[],
    },
    Step {
        title: "Add a bucket policy",
        text: "Press *Edit* next to *Bucket policy*, paste it and save.",
        button: Some(("Copy policy", Does::CopyPolicy)),
        fields: &[],
    },
    OWN_DOMAIN,
];

const OTHER_LINKS: [Step; 2] = [
    Step {
        title: "Make your bucket public",
        text: "At your provider or on your own server.",
        button: None,
        fields: &[],
    },
    Step {
        title: "Check the address",
        text: "Where everyone can open the files in your bucket.",
        button: None,
        fields: &[Field::Public],
    },
];

impl Provider {
    pub const ALL: [Self; 4] = [Self::Cloudflare, Self::Backblaze, Self::Amazon, Self::Other];

    /// By the address of a storage.
    pub fn of(address: &str) -> Self {
        let host = address.split_once("://").map_or(address, |(_, rest)| rest);
        let host = host.split(['/', ':']).next().unwrap_or_default().to_ascii_lowercase();
        let ends = [(".r2.cloudflarestorage.com", Self::Cloudflare), (".backblazeb2.com", Self::Backblaze), (".amazonaws.com", Self::Amazon)];
        ends.iter().find(|(end, _)| host.ends_with(end)).map_or(Self::Other, |(_, provider)| *provider)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Cloudflare => "Cloudflare R2",
            Self::Backblaze => "Backblaze B2",
            Self::Amazon => "Amazon S3",
            Self::Other => "Other",
        }
    }

    /// What tells it from the others, in a few words.
    pub fn detail(self) -> &'static str {
        match self {
            Self::Cloudflare => "10 GB free",
            Self::Backblaze => "10 GB free, no card",
            Self::Amazon => "Pay per use",
            Self::Other => "Any S3 storage",
        }
    }

    /// To connect a storage.
    pub fn steps(self) -> &'static [Step] {
        match self {
            Self::Cloudflare => &CLOUDFLARE,
            Self::Backblaze => &BACKBLAZE,
            Self::Amazon => &AMAZON,
            Self::Other => &OTHER,
        }
    }

    /// To get links that never expire.
    pub fn link_steps(self) -> &'static [Step] {
        match self {
            Self::Cloudflare => &CLOUDFLARE_LINKS,
            Self::Backblaze => &BACKBLAZE_LINKS,
            Self::Amazon => &AMAZON_LINKS,
            Self::Other => &OTHER_LINKS,
        }
    }

    /// What an empty field says: how it is called on their page, or what it
    /// looks like there.
    pub fn hint(self, field: Field) -> &'static str {
        match (field, self) {
            (Field::Bucket, _) => "Bucket name",
            (Field::Endpoint, _) => self.example(),
            (Field::Public, Self::Cloudflare) => "https://pub-\u{2026}.r2.dev",
            (Field::Public, _) => "https://clips.example.com",
            (Field::KeyId, Self::Backblaze) => "keyID",
            (Field::Secret, Self::Backblaze) => "applicationKey",
            (Field::KeyId, _) => "Access Key ID",
            (Field::Secret, _) => "Secret Access Key",
        }
    }

    fn example(self) -> &'static str {
        match self {
            Self::Cloudflare => "https://\u{2026}.r2.cloudflarestorage.com",
            Self::Backblaze => "s3.us-east-005.backblazeb2.com",
            Self::Amazon => "s3.amazonaws.com",
            Self::Other => "s3.example.com",
        }
    }

    /// Where nobody has to look it up. Amazon says itself where a bucket is.
    pub fn endpoint(self) -> Option<&'static str> {
        (self == Self::Amazon).then_some("s3.amazonaws.com")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_by_the_address() {
        for (address, provider) in [
            ("https://1a2b.r2.cloudflarestorage.com", Provider::Cloudflare),
            ("https://1a2b.eu.r2.cloudflarestorage.com/clips", Provider::Cloudflare),
            ("s3.us-east-005.backblazeb2.com", Provider::Backblaze),
            ("https://s3.eu-central-1.amazonaws.com", Provider::Amazon),
            ("https://nas.lan:9000", Provider::Other),
            ("https://example.com/.amazonaws.com", Provider::Other),
            ("", Provider::Other),
        ] {
            assert_eq!(Provider::of(address), provider, "{address}");
        }
        assert!(Provider::ALL.into_iter().all(|provider| Provider::of(provider.example()) == provider));
    }

    #[test]
    fn every_provider_asks_for_all_it_takes() {
        for provider in Provider::ALL {
            let fields: Vec<Field> = provider.steps().iter().flat_map(|step| step.fields).copied().collect();
            for field in [Field::Bucket, Field::KeyId, Field::Secret] {
                assert_eq!(fields.iter().filter(|f| **f == field).count(), 1, "{provider:?} {field:?}");
            }
            assert_eq!(fields.contains(&Field::Endpoint), provider.endpoint().is_none(), "{provider:?}");
            let last = provider.link_steps().last().unwrap();
            assert_eq!(last.fields, [Field::Public], "{provider:?}");
        }
    }

    fn all_steps() -> impl Iterator<Item = &'static Step> {
        Provider::ALL.into_iter().flat_map(|provider| provider.steps().iter().chain(provider.link_steps()))
    }

    #[test]
    fn steps_are_written_right() {
        for step in all_steps() {
            assert!(step.text.len() <= 105 && step.text.ends_with('.'), "one line: {}", step.text);
            assert_eq!(step.text.matches('*').count() % 2, 0, "{}", step.text);
            assert!(!matches!(step.button, Some((_, Does::Open(page))) if !page.starts_with("https://")), "{}", step.title);
        }
    }
}
