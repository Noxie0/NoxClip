//! Whether a game has the screen to itself, so that no other window can be seen
//! over it. Only the player can change that, in the game: NoxClip presses no
//! keys there.

use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};

/// Exclusive full screen: nothing can be seen over the game, and some windows
/// on top would throw it out of it.
pub fn has_screen_to_itself() -> bool {
    // SAFETY: only asks.
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|state| state == QUNS_RUNNING_D3D_FULL_SCREEN)
}
