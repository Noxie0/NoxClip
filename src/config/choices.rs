//! Settings where one of a few things is picked, that have nothing to do
//! with the picture.

/// Declares things to pick from, each with the text it is shown as. The names
/// are what the settings file holds, so they may not be changed casually.
macro_rules! choices {
    (
        $(#[$about:meta])*
        $name:ident { $( $(#[$note:meta])* $choice:ident = $label:literal, )* }
    ) => {
        $(#[$about])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
        pub enum $name { $( $(#[$note])* $choice, )* }

        impl $name {
            pub const ALL: [Self; [$($label),*].len()] = [$(Self::$choice),*];

            pub fn label(self) -> &'static str {
                match self { $( Self::$choice => $label, )* }
            }
        }
    };
}
pub(super) use choices;

choices! {
    /// The moments Rewarp can play a sound for.
    UiSound {
        Clip = "Clip saved",
        Screenshot = "Screenshot taken",
        Bookmark = "Bookmark added",
        /// Only in old files: starting and stopping were one.
        Recording = "Recording started",
        RecordStart = "Recording started",
        RecordStop = "Recording stopped",
        Countdown = "Countdown",
        /// Only in old files: unmuted and muted were one.
        Microphone = "Microphone on",
        MicOn = "Microphone on",
        MicOff = "Microphone muted",
    }
}

impl UiSound {
    /// Those there are now, in the order they are shown in.
    pub const NOW: [Self; 8] =
        [Self::Clip, Self::Screenshot, Self::Bookmark, Self::MicOn, Self::MicOff, Self::RecordStart, Self::RecordStop, Self::Countdown];

    /// What one from an old file stands for.
    pub(super) fn split(self) -> Vec<Self> {
        match self {
            Self::Recording => vec![Self::RecordStart, Self::RecordStop],
            Self::Microphone => vec![Self::MicOn, Self::MicOff],
            now => vec![now],
        }
    }
}

choices! {
    /// Where **Upload** sends a clip.
    UploadTo {
        Noxie = "pic.noxie.xyz",
        /// The one in `CloudSettings`.
        Own = "Own storage",
    }
}

choices! {
    /// Whether the app saves power; `Auto` leaves the decision to the app.
    EcoMode {
        Auto = "Auto",
        On = "On",
        Off = "Off",
    }
}

choices! {
    /// What is made by itself while a game reports its kills.
    AutoKeep {
        /// A clip of every moment.
        Clips = "Clips",
        /// One recording of the match, with the moments marked in it.
        Matches = "Whole matches",
        Both = "Both",
    }
}

choices! {
    /// What appears in the corner after a screenshot.
    ScreenshotCard {
        Picture = "Picture",
        Minimal = "Minimal",
        Off = "Off",
    }
}

choices! {
    /// How much the overlay over a game tells.
    OverlayMode {
        /// The frame rate and nothing else.
        Simple = "Simple",
        /// And how busy and warm the PC is.
        Advanced = "Advanced",
        /// Everything there is.
        Expanded = "Expanded",
        /// What the user ticked.
        Custom = "Custom",
    }
}

choices! {
    /// What the overlay can show in its custom mode, one line each. In this
    /// order until the user moves them.
    OverlayItem {
        Fps = "FPS",
        Average = "Average",
        Low1 = "1% low",
        Low01 = "0.1% low",
        FrameTime = "Frame time",
        Graph = "Frame time graph",
        Gpu = "GPU",
        GpuTemperature = "GPU temp",
        GpuClock = "GPU clock",
        GpuPower = "GPU power",
        GpuFan = "GPU fan",
        Vram = "VRAM",
        Cpu = "CPU",
        CpuTemperature = "CPU temp",
        CpuClock = "CPU clock",
        CpuPower = "CPU power",
        TopCore = "Top core",
        Ram = "RAM",
        GameRam = "Game RAM",
        Network = "Network",
        Resolution = "Resolution",
        Time = "Time",
    }
}

choices! {
    /// Where the overlay with the frame rate is in a game.
    OverlayPlace {
        TopLeft = "Top left",
        TopRight = "Top right",
        BottomLeft = "Bottom left",
        BottomRight = "Bottom right",
        /// Wherever the user put it.
        Custom = "Custom",
    }
}

choices! {
    /// How the snipping tool looks: the bar while a screenshot is taken, and the window.
    SnipBar {
        /// A button with a word for everything.
        Full = "Default",
        /// In the bar, what belongs together is in a menu. The window has icons only.
        Small = "Minimal",
    }
}

choices! {
    /// Everything a hotkey can be set for.
    Hotkey {
        SaveClip = "Save clip",
        Replay = "Instant replay on or off",
        Record = "Start or stop recording",
        Bookmark = "Add bookmark",
        Microphone = "Mute microphone",
        Screenshot = "Take screenshot",
        QuickScreenshot = "Quick screenshot",
        PushToTalk = "Push to talk key",
        Overlay = "Show or hide the overlay",
        OverlayMode = "Next overlay mode",
        Benchmark = "Start or stop benchmark",
        MoveOverlay = "Move overlay in the game",
    }
}
