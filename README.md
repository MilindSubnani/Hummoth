<div align="center">
  <img src="native/assets/app-icons/icon.png" width="128" height="128" alt="Hummoth icon"/>
  <h1>Hummoth</h1>
  <p>A music player for Windows and iPhone.</p>
</div>

Hummoth is a changed version of **[Mochy Desktop](https://github.com/ryukeicii/Mochy-Desktop)**, which comes from **[Mochy Music](https://github.com/realidkroo/Mochy-Music)** by realidkroo. Most of what you see here is their work. [NOTICE](NOTICE) lists what changed.

It's early and made for personal use, so expect bugs.

## Install

Get the files from this project's Releases page.

- **Windows 10 or 11:** download `Hummoth-<version>-win64.exe` and open it. The app isn't signed, so Windows shows a warning. Press **More info**, then **Run anyway**, only if you got the file from this page.
- **iPhone, iOS 15 or newer:** download `Hummoth-<version>-ios.ipa` and install it with AltStore or Sideloadly. With a free Apple Account you have to refresh it every 7 days.

Hummoth keeps its own data folder, so it can sit beside Mochy without touching its library.

## Good to know

- **Listen together over the internet** needs a room server that everyone can reach. [mochy-server](https://github.com/ryukeicii/mochy-server) runs for free on Cloudflare, or on any computer with Docker. Rooms on the same Wi-Fi need nothing.
- **Sound strings** put every part of the sound on a string of its own: extra volume, bass, middle, treble, voice, drums, music, pitch, speed, width and echo. Slide for more or less, hold a name to hear only that part. They work on everything the app plays
- **Hummoth DJ** works everything out on your own device, with no account and nothing to pay. It takes the voice, drums, bass and music of two songs apart where they meet and changes them over one at a time, so one song's voice can ride over the other's beat. It skips talking and silence, counts waltzes and dadras in threes, remembers what you like, and keeps whole songs ready in case the internet drops. It maps every sung line from the voice itself, checks it against the written lyrics, and changes singers where a line ends. "Ask me first" has it ask about your mood, what you want to hear, new music, how to mix and what to change from last time, and "What the DJ knows" shows what it learned, with a button to forget each thing. Draw the night to say when it should peak, ask for songs, or use Drop, Build up, Next and Keep this. Only one singer is heard at a time. "Drums from other songs" adds a third song's rhythm around a change. "How brave tonight?" sets how much it may do that people notice: mashups, build-ups and surprises, or nothing at all. It suggests the best songs to go on with and says why, tries every change silently before you hear it, and "Train the DJ" lets you pick the better of two mixes. "Friends can tap Fire" shows a code that opens a page on their phones, on the same Wi-Fi, for as long as you leave it on. "Feel the room" is off until you turn it on: it measures only how loud the room is, and never keeps or sends any sound. The DJ doesn't work in a Listen together room.
- **Get ready for a party** fetches a playlist and listens to it beforehand, on Wi-Fi and a charger. A paired computer with Hummoth open does the listening for a phone.
- **Data and battery** in Settings shows what the app used and lets you choose how much it may. Songs you've played are kept on the device, up to 1 GB.
- **Easier to use** in Settings has bigger text, less movement, and taps in place of holding. Screen readers and the keyboard work on every screen.
- **Best bits** keeps the part of a song you love (More, Keep the best bit) and plays them one after another from the library.
- **Your own moth** on the You page grows from what you listen to, and flies in the player once you've played 20 songs. It's worked out on your device.
- **Play along** puts your hands on the song: spin the record to scratch, hold a wing for echo, and switch the voice, drums, bass and music off and on. Everything lands on the beat.
- **Sing** takes the singer out and fills the screen with the words. The song is taken apart on your device a few seconds ahead of what you hear, so it needs a moment first, and some songs keep a little of the voice.
- **Throw it**: with two devices paired in Settings, Devices, pull the cover up and let go, and the song goes on playing on the other one.
- **Signing in to YouTube Music** is optional and on Windows only. The sign-in is kept in a file on your computer and only sent to YouTube Music.
- **Naming a song nearby** listens for ten seconds when you press the microphone. Only a fingerprint of the sound goes to Shazam, never the recording or where you are.
- **Backups** never include your passwords for the server they go to, or your YouTube Music sign-in.

## Build it yourself

GitHub builds both apps on every push. See [.github/workflows/build.yml](.github/workflows/build.yml).

To run it on your computer, install [Rust](https://rustup.rs) and, on Windows, the Visual Studio Build Tools with **Desktop development with C++**. Then:

```bash
cd native
cargo run --release
```

`cargo test` in `core` and in `native` runs the tests. The iPhone app needs a Mac: `./scripts/build-ios.sh --release`.

Last.fm and Discord need your own keys. Type them under Settings, Integrations, or set `LASTFM_API_KEY`, `LASTFM_SECRET` and `DISCORD_CLIENT_ID` when you build. Never commit keys.

## Disclaimer

Hummoth is an independent, unofficial project for personal and educational use, with no warranty of any kind.

- We deeply respect the hard work of artists, musicians and content creators. Without them there is no Hummoth either. Please subscribe to Apple Music or YouTube Premium to support the creators you listen to.
- It is **not affiliated with, endorsed by, or sponsored by** YouTube, YouTube Music, Google, Apple, Last.fm, ListenBrainz, Discord or any other service it can connect to. All names, logos and brands belong to their respective owners.
- Hummoth does not host, store or distribute any music. Everything is fetched from third-party services when you ask for it, and those services can change or stop working at any time.
- You are responsible for how you use the app, including the terms of service of the accounts and services you connect and the copyright laws where you live.

## License

[GPL-3.0](LICENSE), the same as Mochy. If you share a changed copy, share its source too and keep the credits. Mochy's authors also ask that forks stay free, with no paywalls.

---

## These incredible projects helped mochy a lot! check them out too :3

- **[Mochy Music](https://github.com/realidkroo/mochy-music)**, the Android app this one comes from. The design, the transport animations and the Mochy Link protocol all started there.
- **[Mochy Desktop](https://github.com/ryukeicii/Mochy-Desktop)**, the app Hummoth is built on, by ryukeicii and its contributors.
- **[AutoEq](https://github.com/jaakkopasanen/AutoEq)** ([Web](https://autoeq.app)), the headphone equalizer profiles.
- **[Figtree](https://github.com/erikdkennedy/figtree)** by Erik Kennedy and **[Unbounded](https://github.com/googlefonts/unbounded)** by NaN and the Web3 Foundation, the typefaces. Both are under the SIL Open Font License, kept beside them in `native/assets/fonts`.
- **[Inter](https://github.com/rsms/inter)** by [rsms](https://github.com/rsms), the typeface for add-ons and older looks.
- **[wgpu](https://github.com/gfx-rs/wgpu)**, drawing on Metal, DirectX 12, Vulkan and OpenGL from one codebase.
- **[winit](https://github.com/rust-windowing/winit)**, the window and input.
- **[cosmic-text](https://github.com/pop-os/cosmic-text)**, text shaping and font fallback.
- **[taffy](https://github.com/DioxusLabs/taffy)**, flexbox and grid layout.
- **[Symphonia](https://github.com/pdeljanov/Symphonia)** and **[cpal](https://github.com/RustAudio/cpal)**, decoding and playing the audio.
- **[resvg](https://github.com/linebender/resvg)**, the icons.
- **[Lindera](https://github.com/lindera/lindera)**, Japanese lyric readings.
- **[wry](https://github.com/tauri-apps/wry)**, the window YouTube Music's sign-in page opens in.
- **[tokio-tungstenite](https://github.com/snapview/tokio-tungstenite)**, the line to a room when you listen together.
- **[Tokio](https://github.com/tokio-rs/tokio)** and **[reqwest](https://github.com/seanmonstar/reqwest)**, talking to YouTube Music, the lyrics sites and everything else.
- **[lofty](https://github.com/Serial-ATA/lofty-rs)**, reading tags and artwork from your local files.
- **[rusqlite](https://github.com/rusqlite/rusqlite)**, reading the phone's library when it syncs.
- **[mdns-sd](https://github.com/keepsimple1/mdns-sd)** and **[ring](https://github.com/briansmith/ring)**, finding your phone on the wi-fi and pairing with it safely.

---

## Open source APIs mochy talks to!!

These are the open source APIs mochy gets its lyrics from. They r free for everyone because of these good people, so go give them a star!

- **Better Lyrics API** by [Boidushya](https://github.com/boidushya) ([repos](https://github.com/better-lyrics/api))
- **LyricsPlus** by [Ibra Al Tabian](https://github.com/ibratabian17) ([repos](https://github.com/ibratabian17/LyricsPlus))
- **SimpMusic Lyrics** by [maxrave-dev](https://github.com/maxrave-dev) ([repos](https://github.com/maxrave-dev/SimpMusic))
- **LRCLIB** by [tranxuanthang](https://github.com/tranxuanthang) ([repos](https://github.com/tranxuanthang/lrclib) / [Website](https://lrclib.net/))
- **Unison Lyrics** ([repos](https://github.com/better-lyrics/unison))
- **lrc.red** ([Web](https://lrc.red)), word timed lyrics for millions of songs, free for everyone
