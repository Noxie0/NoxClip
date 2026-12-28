//! What this changed version of Rewarp leaves out. The code stays, so changes
//! from the original can still be merged; nothing left out here goes online.

/// Our number on top of the Rewarp version. tools/release.ps1 raises it;
/// 0 is a Rewarp version that NoxClip has not released yet.
pub const BUILD: u32 = 8;

/// The version of NoxClip, written like the tags of its releases.
pub fn version() -> String {
    format!("{}-noxclip.{BUILD}", env!("CARGO_PKG_VERSION"))
}

/// Looks for a newer release of NoxClip, never for one of the original, which
/// would replace this version.
pub const UPDATES: bool = true;
/// "What's new" tells the news of the original.
pub const NEWS: bool = false;
/// Reports would reach the makers of the original, who cannot help with this one.
pub const REPORTS: bool = false;
/// The status on Discord, with an application of our own there.
pub const DISCORD: bool = true;
