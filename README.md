<p align="center">
  <img src="banner.png" alt="Tunely" width="100%">
</p>

<p align="center">
  <a href="https://github.com/G4rnek/Tunely/releases/latest/download/Tunely.exe">
    <img src="download-button.png" alt="Download Tunely.exe" width="280">
  </a>
  <br>
  <a href="https://github.com/G4rnek/Tunely/releases/latest/download/Tunely-linux-x86_64">Linux (x86_64)</a>
</p>

A lightweight Spotify client for Windows and Linux with a built-in player, equalizer, synced lyrics, a library panel and one-click updates.
Built with Rust, [librespot](https://github.com/librespot-org/librespot) and [egui](https://github.com/emilk/egui): a native window, no browser engine, no Electron.

64-bit Windows 10 and 11, or 64-bit Linux (X11 or Wayland). Needs a **Spotify Premium** account.
If Windows SmartScreen appears, click **More info → Run anyway**. The app is not code-signed yet.
On Linux, make the file executable and run it: `chmod +x Tunely-linux-x86_64 && ./Tunely-linux-x86_64`.

> Unofficial project, not affiliated with Spotify AB. Spotify is a trademark of Spotify AB.

**[Polski opis poniżej](#-po-polsku)**

## Features

| Area | What it does |
|---|---|
| **Library** | Playlists, albums and artists in a side panel: pinning, filter, list or grid, collapsing, drag to reorder |
| **Playlists** | Colors taken from the cover, sorting by column, filter; whole playlists load at once and are cached on disk |
| **Search** | Top result, songs, albums, artists and playlists, recent searches |
| **Artists** | Popular songs, releases, Follow |
| **Player** | Built-in librespot player visible in Spotify Connect, gapless playback, autoplay, media keys, audio cache (recent songs start without waiting) |
| **Spotify Connect** | Playback state is pushed by Spotify, also for your phone or speaker, instead of being polled |
| **Equalizer** | Ten bands with presets, adapted from [Spotifast](https://github.com/crmne/spotifast) |
| **Right panel** | Queue, recent, synced lyrics (Spotify, with [LRCLIB](https://lrclib.net) as a fallback) and devices with audio output selection |
| **Full screen** | Cover with a flowing background and lyrics next to it, highlighted line by line |
| **Look** | Colors that follow the playing cover (**Dynamic**, or **Full Dynamic** with the lyrics background behind the whole app), dark and light theme, English and Polish |
| **Tray** | Closing the window keeps the music playing next to the clock (Windows) |
| **Soloist** | Optional second playback engine, Spotify's own player, for accounts the built-in one cannot play on |
| **Updates** | Checks GitHub at start and shows an **Update** button next to the app name |

Light on resources: one process of about 140 MB of RAM in total, including the graphics driver (version 1.x needed about 400 MB with its WebView2 processes).
The window redraws only when something changes, and not at all while it is minimized.

At startup Tunely asks GitHub whether a newer release exists. When there is one, an **Update** button appears next to the app name in the top-left corner.
Nothing is installed without your click. The download comes only from this repository's releases and must match the SHA-256 checksum published by GitHub.
You can also check manually in **Settings → About**.

## First start

1. Open <https://developer.spotify.com/dashboard> and choose **Create app**.
2. Add `http://127.0.0.1:8990/login` to **Redirect URIs** and tick **Web API**.
   Upgrading from 1.x: the port changed from 8989 to 8990 (so Tunely and Spotifast can sign in side by side). Add the new address in the dashboard.
3. Copy the **Client ID**, paste it into Tunely and sign in. No Client Secret is needed.
4. Open the **Devices** panel and choose **Set up playback** (a second, one-time approval in your browser).

An app in development mode supports up to 5 users, added in **User Management**.

## If songs do not play: Soloist

Some accounts are refused by the built-in player. In **Settings → Playback → Playback engine** choose **Soloist**, then:

1. **Download** the program. Tunely fetches it straight from Spotify; it is not part of this repository or its releases.
2. **Get a key** on Spotify's page, paste it and save. The key is yours only: do not share it.
3. **Pair** once: in the Spotify app on the same network, choose the device ending in "Soloist".

Needs Premium. The equalizer, output selection, audio quality and music-reactive waves work only with the built-in player.
A Soloist version stops working 90 days after its release; download it again in Settings.

## Requirements

- 64-bit Windows 10 or 11 with OpenGL 2.0 graphics (any GPU driver from the last decade)
- or 64-bit Linux (glibc 2.35 or newer, e.g. Ubuntu 22.04+, Fedora 36+) with ALSA or PipeWire/PulseAudio sound and a keyring service (GNOME Keyring, KWallet) for the sign-in tokens
- A Spotify Premium account

## How it reads your library

Playlists, the library, albums and artists are read through the player's own Spotify session, the channel the official apps use.
It has no per-app request quota, so other people's playlists open, artists show popular songs and monthly listeners, and the app does not run into Web API rate limits.
The Web API is used only for search, likes, following, recently played and device control, and the app asks it as rarely as it can.

## Privacy

- Client ID and settings: `%APPDATA%\Tunely\config.json` (Linux: `~/.config/Tunely/config.json`). Sign-in tokens: Windows Credential Manager (Linux: the system keyring).
- Playback errors: `%LOCALAPPDATA%\Tunely\tunely.log` (no tokens). Playlist cache, covers, audio cache (up to 1 GB) and play history: `%LOCALAPPDATA%\Tunely`, each can be cleared in Settings. On Linux all of it is in `~/.local/share/Tunely`.
- With the Soloist engine, the program and its data are in `%LOCALAPPDATA%\Tunely\soloist`; your Soloist key is stored there by Soloist itself.
- The app talks to Spotify and GitHub (update check). When Spotify has no lyrics for a song, it sends the title, artist, album and length to lrclib.net.

## Build

Requires [Rust](https://rustup.rs) and Visual Studio Build Tools (C++ and the Windows SDK). Run in the project folder:

```powershell
cargo build --release
```

On Linux (Debian/Ubuntu) first install `pkg-config libssl-dev libasound2-dev libdbus-1-dev libxkbcommon-dev libwayland-dev`, then run the same command.

Output: `target\release\tunely.exe` (Linux: `target/release/tunely`). If the linker reports `LNK1104`, the path is too long: move the folder closer to the drive root or set `$env:CARGO_TARGET_DIR`.
Keep `Cargo.lock` in the repository: it pins `vergen` 9.0.6, without which librespot 0.8.0 does not compile.

## Credits

- Player: [librespot](https://github.com/librespot-org/librespot) through the [crmne/librespot](https://github.com/crmne/librespot) fork (fixes for audio keys that Spotify refuses)
- Equalizer, limiter and resampler: adapted from [Spotifast](https://github.com/crmne/spotifast) (MIT)
- Lyrics: Spotify, with [LRCLIB](https://lrclib.net) as a fallback
- Optional playback engine: [Spotify Soloist](https://developer.spotify.com/documentation/soloist), downloaded by the user from Spotify under Spotify's terms
- Interface: [egui / eframe](https://github.com/emilk/egui), Google Sans Flex (Material 3 Expressive look), Inter as a fallback

## License

**All rights reserved.** You may view the code and run unmodified copies for personal use. Modifying, redistributing or selling it is not allowed without permission. See [LICENSE](LICENSE) and [third-party notices](THIRD-PARTY-NOTICES.md).

---

## 🇵🇱 Po polsku

Lekki klient Spotify dla Windows i Linuksa: wbudowany odtwarzacz, korektor, synchronizowane teksty, panel biblioteki i aktualizacje jednym kliknięciem.

- **Biblioteka** – playlisty, albumy i wykonawcy: przypinanie, filtr, lista lub siatka, zwijanie, własna kolejność
- **Playlisty** – kolory z okładki, sortowanie po kolumnach, całe playlisty wczytywane od razu i zapamiętywane na dysku
- **Wyszukiwarka** – najlepszy wynik, utwory, albumy, wykonawcy, playlisty i ostatnie wyszukiwania
- **Wykonawcy** – popularne utwory, wydawnictwa, Obserwuj
- **Odtwarzacz** – wbudowany librespot widoczny w Spotify Connect, odtwarzanie bez przerw, autoodtwarzanie, klawisze multimedialne, pamięć podręczna dźwięku
- **Spotify Connect** – stan odtwarzania wypychany przez Spotify (także z telefonu czy głośnika), bez ciągłego odpytywania
- **Korektor** dziesięciopasmowy z presetami
- **Panel z prawej** – kolejka, ostatnie, teksty (Spotify, a w razie braku LRCLIB) i urządzenia z wyborem wyjścia audio
- Pełny ekran z okładką i tekstem, kolory dopasowane do okładki (**Dynamic** albo **Full Dynamic** z tłem z trybu tekstu pod całą aplikacją), motyw ciemny i jasny, polski i angielski
- **Zasobnik** (Windows) – po zamknięciu okna muzyka gra dalej przy zegarze
- **Soloist** – drugi silnik (odtwarzacz od Spotify) dla kont, na których wbudowany nie gra: **Ustawienia → Odtwarzanie → Silnik odtwarzania**, potem pobierz program, wklej własny klucz i raz sparuj w aplikacji Spotify
- **Aktualizacje** – przy starcie aplikacja pyta GitHuba, a przy nowej wersji obok nazwy pojawia się przycisk **Update** (nic nie instaluje się bez kliknięcia)

Interfejs jest natywny (Rust + egui), bez przeglądarki WebView2: cała aplikacja to jeden proces zajmujący ok. 140 MB RAM
(wersja 1.x z WebView2 potrzebowała ok. 400 MB). Okno rysuje się tylko przy zmianach, a zminimalizowane wcale.

**Pierwsze uruchomienie:** w <https://developer.spotify.com/dashboard> utwórz aplikację, jako Redirect URI wpisz `http://127.0.0.1:8990/login`
(przy aktualizacji z wersji 1.x dodaj ten nowy adres: port zmienił się z 8989 na 8990),
skopiuj Client ID do Tunely i zaloguj się, potem w panelu **Urządzenia** wybierz **Skonfiguruj odtwarzanie**. Wymagane jest konto **Spotify Premium**.

Działa na 64-bitowym Windows 10 i 11 oraz 64-bitowym Linuksie (plik `Tunely-linux-x86_64` w wydaniach: `chmod +x`, potem uruchom). Aplikacja jest nieoficjalna i niezwiązana ze Spotify AB.
