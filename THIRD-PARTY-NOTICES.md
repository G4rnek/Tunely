# Third-party notices

## Spotifast

The equalizer, limiter, resampler and volume stage (`src/eq.rs`, `src/limiter.rs`, `src/resample.rs`,
`src/output.rs`) and the equalizer preset values are adapted from
[Spotifast](https://github.com/crmne/spotifast), used under the MIT License:

MIT License

Copyright (c) 2026 Carmine Paolino

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## Other components

- [egui and eframe](https://github.com/emilk/egui): MIT / Apache-2.0. The default egui fonts (Ubuntu-Light, Noto Emoji, emoji-icon-font) are bundled under their own licenses (Ubuntu Font Licence, SIL OFL 1.1, MIT).
- [image](https://github.com/image-rs/image): MIT / Apache-2.0.
- Text and icons use fonts installed with Windows (Segoe UI, Georgia, Segoe Fluent Icons / MDL2 Assets); they are not distributed with the app.
- [librespot](https://github.com/librespot-org/librespot): MIT.


## librespot (crmne/librespot fork)

Playback and Spotify Connect use [librespot](https://github.com/librespot-org/librespot) (MIT License, Copyright (c) 2018 Paul Lietar and contributors)
through the [crmne/librespot](https://github.com/crmne/librespot) fork that [Spotifast](https://github.com/crmne/spotifast) uses. The fork adds fixes for audio keys that Spotify refuses
(asking for keys one at a time with a back-off, a distinct event on refusal) and earlier loading of upcoming tracks. It keeps the MIT License.

## Catalogue reads

src/session_reads.rs reads playlists, the library, albums and artists over the player session. Its approach and parts of its code are adapted from
[Spotifast](https://github.com/crmne/spotifast) (MIT License, Copyright (c) 2026 Carmine Paolino, text above).

## Soloist support

The optional Soloist engine talks to it through [tokio-tungstenite](https://github.com/snapview/tokio-tungstenite) (MIT) and
[futures-util](https://github.com/rust-lang/futures-rs) (MIT / Apache-2.0). Spotify Soloist itself is Spotify's program: it is not included in
this repository or its releases, the user downloads it from Spotify and accepts Spotify's terms.
