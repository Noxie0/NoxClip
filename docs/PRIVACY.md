# Privacy

Everything Rewarp records stays on your PC, unless you upload it to your own cloud
storage. There is no account, no tracking and no statistics.

Without cloud storage, Rewarp goes online for two things:

- **Updates.** While its window is open, it asks GitHub whether there is a new
  version, and downloads that version when you choose to install it. The version
  from the Microsoft Store leaves this to the Store.
- **More languages for Copy text.** If you choose to download them, it gets the
  free PaddleOCR models (about 90 MB) from [Hugging Face](https://huggingface.co/privacy)
  once. Reading text then happens on your PC; your screen is never sent anywhere.

As with every website, both see your IP address then. See
[GitHub's privacy statement](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement).

Unless you turn off "Show activity on Discord", Rewarp tells the Discord app on your PC
which game you are playing. Discord shows it on your profile.

Rewarp does not read your keyboard. It registers your hotkeys with Windows, and
Windows tells it when one of them is pressed. Only if you turn on push to talk
does it check whether that one key is held down, while the microphone is recorded.

## Cloud storage

This is off until you connect a storage of your own in Settings > Cloud storage. Then
Rewarp uploads the clips you choose, or every new clip if you turn on automatic
upload. They go straight from your PC to your storage. We never see them, and what
the company behind your storage may do with them is in its own privacy policy.

Your secret key is kept by Windows in its Credential Manager. It is never in your
settings, backups or reports.

Everyone who has a link you copied can open that clip. A link works for 7 days, or
until you remove the clip if you set up links that never expire.

## Reports

When you press **Report a problem** (or agree after a crash), Rewarp sends what
you wrote and the last 7 days of its log to the Rewarp team. Nothing is sent
unless you press Send, and **View log** shows exactly what goes.

The log says what Rewarp did: versions, your graphics cards and screens, your
settings, which games and full-screen programs were open, and errors. Your
Windows user name, your user folder, the names of your clips and the titles of
windows are taken out first. A random code made on your PC once is sent along,
so reports from one PC can be kept together; it says nothing about you.

Reports go through rewarp.app to the Rewarp Discord bot, which posts them in a
private channel only the team can read. The bot keeps nothing else about them.
