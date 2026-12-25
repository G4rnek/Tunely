//! Angielski jest językiem źródłowym; tu są tłumaczenia na polski.

use std::collections::HashMap;
use std::sync::OnceLock;

const PL: &[(&str, &str)] = &[
    ("Plays", "Odtworzenia"),
    ("Grain", "Ziarnistość"), ("Theme", "Motyw"), ("Light or dark interface.", "Jasny lub ciemny interfejs."),
    ("Dark", "Ciemny"), ("Light", "Jasny"), ("Colors", "Kolory"), ("Default", "Domyślny"), ("Accent color of the dark or light theme.", "Kolor akcentu motywu ciemnego lub jasnego."),
    ("Dynamic follows the cover of the playing song.", "Dynamiczny dopasowuje się do okładki grającego utworu."),
    ("Dynamic", "Dynamiczny"), ("Blue", "Niebieski"), ("Sky", "Błękit"), ("Teal", "Morski"), ("Mint", "Miętowy"),
    ("Lemon", "Cytrynowy"), ("Peach", "Brzoskwiniowy"), ("Cherry", "Wiśniowy"), ("Rose", "Różowy"), ("Lavender", "Lawendowy"),
    ("How rough the background surface looks.", "Jak szorstka jest powierzchnia tła."),
    ("Home", "Start"), ("Search", "Szukaj"), ("Library", "Biblioteka"),
    ("Collapse or expand library", "Zwiń lub rozwiń bibliotekę"),
    ("Search library", "Szukaj w bibliotece"), ("New playlist", "Nowa playlista"),
    ("Grid or list", "Siatka lub lista"), ("Yours", "Twoje"), ("Forward", "Dalej"), ("Back", "Wstecz"),
    ("What do you want to play?", "Czego chcesz posłuchać?"), ("Settings", "Ustawienia"),
    ("Account", "Konto"), ("Nothing playing", "Nic nie gra"), ("Like", "Polub"), ("Shuffle", "Losowo"),
    ("Repeat", "Powtarzaj"), ("Lyrics", "Tekst"), ("Queue", "Kolejka"), ("Devices", "Urządzenia"),
    ("Mute", "Wycisz"), ("Full screen", "Pełny ekran"), ("Volume", "Głośność"),
    ("Previous", "Poprzedni"), ("Next", "Następny"), ("Play / pause", "Odtwarzaj / pauza"),
    ("Welcome to Tunely", "Witaj w Tunely"),
    ("Tunely connects to Spotify through your own free developer app. A Premium account is required.",
     "Tunely łączy się ze Spotify przez Twoją własną, darmową aplikację deweloperską. Wymagane jest konto Premium."),
    ("Open the developer dashboard and choose Create app.", "Otwórz panel deweloperski i wybierz Create app."),
    ("Open dashboard", "Otwórz panel"),
    ("Paste this address into Redirect URIs and tick Web API.", "W polu Redirect URIs wklej adres i zaznacz Web API."),
    ("Copy", "Kopiuj"),
    ("Copy the Client ID and paste it below. No Client Secret is needed.",
     "Skopiuj Client ID i wklej poniżej. Client Secret nie jest potrzebny."),
    ("Client ID (32 characters)", "Client ID (32 znaki)"), ("Sign in with Spotify", "Zaloguj przez Spotify"),
    ("Cancel", "Anuluj"), ("Finish signing in in your browser…", "Dokończ logowanie w przeglądarce…"),
    ("Copied", "Skopiowano"),
    ("Spotify denied access (403). The app owner needs Premium and your account must be added in User Management.",
     "Spotify odmówił dostępu (403). Właściciel aplikacji musi mieć Premium, a Twoje konto być dodane w User Management."),
    ("{0} hr {1} min", "{0} godz. {1} min"), ("{0} songs, {1}", "{0} utw., {1}"), ("{0} songs", "{0} utw."),
    ("The player lost its connection. Reconnecting…", "Odtwarzacz stracił połączenie. Łączę ponownie…"),
    ("Could not start the player: {0}", "Nie udało się uruchomić odtwarzacza: {0}"),
    ("Set up playback on this computer first.", "Najpierw skonfiguruj odtwarzanie na tym komputerze."),
    ("Pick a song first.", "Najpierw wybierz utwór."), ("Start playback first.", "Najpierw włącz odtwarzanie."),
    ("Playing on {0}", "Gra na: {0}"),
    ("Added to Liked Songs", "Dodano do polubionych"), ("Removed from Liked Songs", "Usunięto z polubionych"),
    ("Added to queue", "Dodano do kolejki"), ("Add to queue", "Dodaj do kolejki"),
    ("Remove from Liked Songs", "Usuń z polubionych"), ("Add to Liked Songs", "Dodaj do polubionych"),
    ("Add to playlist", "Dodaj do playlisty"), ("Added to: {0}", "Dodano do: {0}"),
    ("Remove from this playlist", "Usuń z tej playlisty"), ("Removed from playlist", "Usunięto z playlisty"),
    ("Go to album", "Przejdź do albumu"), ("Go to artist", "Przejdź do wykonawcy"),
    ("This song cannot be played here.", "Tego utworu nie można odtworzyć tutaj."), ("Play", "Odtwórz"),
    ("More", "Więcej"), ("Title", "Tytuł"), ("Album", "Album"), ("Date added", "Dodano"), ("Filter", "Filtruj"),
    ("Loading songs", "Wczytywanie utworów"), ("Remove from library", "Usuń z biblioteki"),
    ("Save to library", "Zapisz w bibliotece"), ("Saved to library", "Zapisano w bibliotece"),
    ("Removed from library", "Usunięto z biblioteki"), ("Only the first 10,000 songs are shown.", "Pokazujemy tylko pierwsze 10 000 utworów."),
    ("Gray", "Szary"), ("Show Tunely", "Pokaż Tunely"),
    ("Animation frame rate", "Klatki animacji"),
    ("How smoothly the waves move with the music. Fewer frames use less power.", "Jak płynnie ruszają się fale do muzyki. Mniej klatek to mniejsze zużycie."),
    ("Background blur", "Rozmycie tła"),
    ("Blur of the flowing background in the lyrics view. More blur is easier on the graphics card.", "Rozmycie płynnego tła w widoku z tekstem. Większe rozmycie mniej obciąża kartę graficzną."),
    ("Keep playing in the tray", "Graj dalej w zasobniku"),
    ("Closing the window hides Tunely next to the clock instead of quitting.", "Zamknięcie okna chowa Tunely obok zegara zamiast je kończyć."),("Artist", "Wykonawca"), ("Playlist", "Playlista"),
    ("Podcast", "Podcast"), ("Load more", "Wczytaj więcej"), ("Song", "Utwór"),
    ("Good morning", "Dzień dobry"), ("Good evening", "Dobry wieczór"),
    ("What shall we listen to today?", "Czego dziś posłuchamy?"),
    ("Recently played", "Ostatnio słuchane"), ("Your playlists", "Twoje playlisty"),
    ("Top artists", "Ulubieni wykonawcy"), ("Most played this month", "Najczęściej grane w tym miesiącu"),
    ("Played on this computer", "Grane na tym komputerze"),
    ("All", "Wszystko"), ("Songs", "Utwory"), ("Albums", "Albumy"), ("Artists", "Wykonawcy"),
    ("Playlists", "Playlisty"), ("No results.", "Brak wyników."), ("Top result", "Najlepszy wynik"),
    ("Liked Songs", "Polubione utwory"), ("You have no liked songs yet.", "Nie masz jeszcze polubionych utworów."),
    ("Following", "Obserwujesz"), ("Follow", "Obserwuj"), ("Releases", "Wydawnictwa"),
    ("Pin or unpin in library", "Przypnij lub odepnij w bibliotece"),
    ("Delete playlist", "Usuń playlistę"), ("Delete playlist?", "Usunąć playlistę?"), ("Delete", "Usuń"),
    ("Saves: {0}", "Zapisy: {0}"), ("This playlist is empty.", "Ta playlista jest pusta."),
    ("Spotify does not share the songs of other people’s playlists with apps in development mode. You can still play it.",
     "Spotify nie udostępnia listy utworów cudzych playlist aplikacjom w trybie deweloperskim. Nadal możesz ją odtworzyć."),
    ("The queue is empty.", "Kolejka jest pusta."),
    ("Play something and the lyrics will show up here.", "Włącz utwór, a tekst pojawi się tutaj."),
    ("Instrumental track.", "Utwór instrumentalny."), ("No lyrics found.", "Nie znaleziono tekstu."),
    ("Lyrics: {0}", "Tekst: {0}"),
    ("Reconnect", "Połącz ponownie"), ("Start player", "Uruchom odtwarzacz"),
    ("Set up playback", "Skonfiguruj odtwarzanie"), ("Player ready", "Odtwarzacz gotowy"),
    ("This computer", "Ten komputer"), ("The player is stopped.", "Odtwarzacz jest zatrzymany."),
    ("Needs a one-time, separate approval in your browser.", "Wymaga jednorazowej, osobnej zgody w przeglądarce."),
    ("{0} monthly listeners", "{0} słuchaczy miesięcznie"), ("{0} followers", "{0} obserwujących"),
    ("Copy diagnostics", "Kopiuj diagnostykę"), ("Diagnostics", "Diagnostyka"),
    ("Diagnostics copied. Paste them into a message.", "Skopiowano diagnostykę. Wklej ją do wiadomości."),
    ("Version, account type and the latest log lines, without any tokens. Send them when something does not play.",
     "Wersja, rodzaj konta i ostatnie linie logu, bez tokenów. Wyślij je, gdy coś nie gra."),
    ("Updating… {0}%", "Aktualizacja… {0}%"), ("Update to {0}", "Zaktualizuj do {0}"),
    ("Update failed: {0}", "Nie udało się zaktualizować: {0}"),
    ("Version {0}", "Wersja {0}"), ("Check for updates", "Sprawdź aktualizacje"), ("Updates", "Aktualizacje"),
    ("Cannot check for updates now.", "Nie można teraz sprawdzić aktualizacji."),
    ("Version {0} is available.", "Dostępna jest wersja {0}."), ("You have the latest version.", "Masz najnowszą wersję."),
    ("See more", "Pokaż więcej"), ("Show less", "Pokaż mniej"), ("Popular", "Popularne"),
    ("Shuffle play", "Odtwarzaj losowo"), ("Edit details", "Edytuj szczegóły"), ("Copy link", "Kopiuj link"),
    ("Link copied", "Skopiowano link"), ("Save", "Zapisz"), ("Name", "Nazwa"),
    ("Audio output", "Wyjście audio"), ("System default", "Domyślne systemowe"),
    ("Available devices", "Dostępne urządzenia"), ("No devices found.", "Nie znaleziono urządzeń."),
    ("Refresh", "Odśwież"), ("active", "aktywne"), ("Switched to: {0}", "Przełączono na: {0}"),
    ("Try again", "Spróbuj ponownie"),
    ("Custom order", "Własna kolejność"), ("Spotify default", "Domyślna Spotify"),
    ("Alphabetical", "Alfabetycznie"), ("By creator", "Wg twórcy"),
    ("Pin", "Przypnij"), ("Unpin", "Odepnij"), ("Nothing here.", "Brak pozycji."), ("Create", "Utwórz"),
    ("Sign out?", "Wylogować?"),
    ("The sign-in tokens will be removed from this computer.", "Tokeny zostaną usunięte z tego komputera."),
    ("Sign out", "Wyloguj"), ("Light theme", "Jasny motyw"), ("Dark theme", "Ciemny motyw"),
    ("Playback on this computer", "Odtwarzanie na tym komputerze"), ("Status: {0}", "Stan: {0}"),
    ("Ready", "Gotowy"), ("Stopped", "Zatrzymany"), ("Not set up", "Nieskonfigurowany"),
    ("This computer is a Spotify Connect device.", "Ten komputer jest urządzeniem Spotify Connect."),
    ("Playback engine", "Silnik odtwarzania"), ("Built-in", "Wbudowany"),
    ("Soloist is Spotify's own player. Choose it if songs do not play with the built-in one. Requires Premium.", "Soloist to odtwarzacz od Spotify. Wybierz go, jeśli z wbudowanym piosenki nie grają. Wymaga Premium."),
    ("1. Soloist program", "1. Program Soloist"),
    ("Downloaded straight from Spotify. By using it you accept Spotify's terms. Each version works for 90 days, then download it again.", "Pobierany prosto ze Spotify. Używając go, akceptujesz warunki Spotify. Każda wersja działa 90 dni, potem pobierz ją ponownie."),
    ("Download", "Pobierz"), ("Download again", "Pobierz ponownie"),
    ("2. Your Soloist key", "2. Twój klucz Soloist"), ("Soloist key", "Klucz Soloist"), ("Get a key", "Zdobądź klucz"),
    ("Saved. Paste a new one to replace it.", "Zapisany. Wklej nowy, żeby go zmienić."),
    ("Create it on Spotify's page and paste it here. Do not share it with anyone.", "Utwórz go na stronie Spotify i wklej tutaj. Nikomu go nie udostępniaj."),
    ("3. Pairing: {0}", "3. Parowanie: {0}"), ("Waiting for pairing", "Czeka na sparowanie"), ("Starting…", "Uruchamianie…"), ("Restart", "Uruchom ponownie"),
    ("Open the Spotify app on this network, tap the devices icon and choose \"{0}\". You do this once.", "Otwórz aplikację Spotify w tej samej sieci, kliknij ikonę urządzeń i wybierz „{0}”. Robisz to raz."),
    ("Music plays through Soloist. The equalizer, output choice and audio quality work only with the built-in player.", "Muzyka gra przez Soloist. Korektor, wybór wyjścia i jakość dźwięku działają tylko z wbudowanym odtwarzaczem."),
    ("Soloist only plays the music. The library and search still use your own Spotify app, so sign in below too.", "Soloist tylko gra muzykę. Biblioteka i wyszukiwanie nadal idą przez Twoją aplikację Spotify, więc zaloguj się też niżej."),
    ("Soloist is ready", "Soloist jest gotowy"),
    ("Spotify refuses to play here. Try the Soloist engine in Settings.", "Spotify odmawia odtwarzania. Wypróbuj silnik Soloist w ustawieniach."),
    ("Device name", "Nazwa urządzenia"),
    ("How this computer appears in Spotify Connect.", "Pod tą nazwą widać komputer w Spotify Connect."),
    ("Audio quality", "Jakość dźwięku"), ("Higher bitrates use more data.", "Wyższa jakość zużywa więcej danych."),
    ("Normal", "Normalna"), ("High", "Wysoka"), ("Very high", "Bardzo wysoka"),
    ("Normalize volume", "Wyrównywanie głośności"),
    ("Keep loud and quiet tracks at a similar level.", "Zbliżona głośność cichych i głośnych utworów."),
    ("Autoplay", "Autoodtwarzanie"),
    ("Keep playing similar songs when your music ends.", "Po końcu muzyki grają podobne utwory."),
    ("Gapless playback", "Odtwarzanie bez przerw"),
    ("Play tracks without silence between them.", "Bez ciszy między utworami."),
    ("Start with your computer", "Uruchamiaj z systemem"),
    ("Open Tunely when you sign in to Windows.", "Otwiera Tunely po zalogowaniu do Windows."),
    ("Off", "Wyłączone"), ("With the window", "Z oknem"), ("Minimized", "Zminimalizowane"),
    ("Appearance", "Wygląd"), ("Language", "Język"), ("Language of the interface.", "Język interfejsu."),
    ("Theme", "Motyw"), ("Dark", "Ciemny"), ("Light", "Jasny"), ("System", "Systemowy"),
    ("Follow Windows, dark or light.", "Jak w Windows, ciemny albo jasny."),
    ("Equalizer", "Korektor"),
    ("A ten-band equalizer for playback on this computer. It does not affect other devices.",
     "Dziesięciopasmowy korektor dla tego komputera. Nie wpływa na inne urządzenia."),
    ("Flat", "Płaski"), ("Bass Booster", "Więcej basu"), ("Treble Booster", "Więcej sopranu"),
    ("Vocal Booster", "Więcej wokalu"), ("Rock", "Rock"),
    ("Preset name", "Nazwa ustawienia"), ("Save preset", "Zapisz"), ("Remove preset", "Usuń ustawienie"),
    ("You can save up to 5 presets.", "Możesz zapisać do 5 ustawień."), ("Pre", "Wzm"),
    ("Signed in as {0}", "Zalogowano jako {0}"), ("Spotify registration", "Rejestracja w Spotify"),
    ("Tunely connects with the Client ID you registered with Spotify.",
     "Tunely łączy się przez zarejestrowany przez Ciebie Client ID."),
    ("Storage", "Pamięć"), ("Artwork cache · {0}", "Pamięć okładek · {0}"),
    ("Playlist cache · {0}", "Pamięć playlist · {0}"), ("Audio cache · {0}", "Pamięć dźwięku · {0}"),
    ("Play history · {0}", "Historia odtwarzania · {0}"), ("Stored in {0}", "Zapisane w {0}"),
    ("Songs played here are stored in {0}. This file is never uploaded.",
     "Utwory grane tutaj są w {0}. Ten plik nigdzie nie jest wysyłany."),
    ("Clear artwork", "Wyczyść okładki"), ("Clear playlists", "Wyczyść playlisty"),
    ("Clear audio", "Wyczyść dźwięk"), ("Clear history", "Wyczyść historię"), ("Cleared", "Wyczyszczono"),
    ("Sign-in", "Logowanie"),
    ("Sign-ins are saved in the Windows Credential Manager.", "Logowanie jest zapisane w Menedżerze poświadczeń Windows."),
    ("About", "O programie"),
    ("Built with Rust, egui and librespot. Not affiliated with Spotify.",
     "Napisane w Rust, egui i librespot. Projekt niezwiązany ze Spotify."),
    ("Made by {0}", "Autor: {0}"), ("Close", "Zamknij"), ("Quit", "Wyjście"),
    ("Playback settings applied.", "Ustawienia odtwarzania zastosowane."),
    ("Spotify refused to unlock the audio. Trying again in {0} s.",
     "Spotify odmówił odblokowania dźwięku. Ponowna próba za {0} s."),
    ("Dark cover", "Ciemna okladka"), ("Light cover", "Jasna okladka"), ("Colors from album cover", "Kolory z okładki"),
    ("The app takes its colors from the song that is playing.", "Aplikacja bierze kolory z grającego utworu."),
    ("Recent", "Ostatnie"), ("Playing from", "Gra z"), ("Now playing", "Teraz gra"), ("Next up", "Następne"),
    ("Playback", "Odtwarzanie"), ("Recent searches", "Ostatnio wyszukiwane"), ("Clear", "Wyczyść"),
    ("Suggested for you", "Proponowane dla Ciebie"),
    // interfejs egui
    ("Welcome to Tunely", "Witaj w Tunely"),
    ("Tunely uses your own Spotify app. It takes two minutes, once.",
     "Tunely korzysta z Twojej własnej aplikacji Spotify. To zajmie dwie minuty, tylko raz."),
    ("Open the Spotify developer dashboard and create an app.", "Otwórz panel deweloperski Spotify i utwórz aplikację."),
    ("Add this Redirect URI to the app and tick Web API:", "Dodaj w aplikacji ten Redirect URI i zaznacz Web API:"),
    ("Copy the Client ID of the app and paste it here:", "Skopiuj Client ID aplikacji i wklej go tutaj:"),
    ("Finish signing in in the browser window that just opened.", "Dokończ logowanie w oknie przeglądarki, które się właśnie otworzyło."),
    ("Playback needs Spotify Premium. Your login stays on this computer (Windows Credential Manager).",
     "Odtwarzanie wymaga Spotify Premium. Logowanie zostaje na tym komputerze (Menedżer poświadczeń Windows)."),
    ("Your Library", "Twoja biblioteka"), ("Search in library", "Szukaj w bibliotece"),
    ("Playlist created", "Utworzono playlistę"), ("Playlist deleted", "Usunięto playlistę"), ("Remove", "Usuń"),
    ("Exit full screen", "Wyjdź z pełnego ekranu"), ("Instrumental", "Utwór instrumentalny"),
    ("No lyrics for this song.", "Brak tekstu dla tego utworu."),
    ("Devices appear here when Spotify is open on them.", "Urządzenia pojawiają się tu, gdy jest na nich otwarty Spotify."),
    ("No other devices found. Open Spotify on your phone or speaker.",
     "Nie znaleziono innych urządzeń. Otwórz Spotify na telefonie lub głośniku."),
    ("Playing", "Gra"), ("Spotify Connect", "Spotify Connect"),
    ("This computer · not connected", "Ten komputer · nie połączono"),
    ("This computer · playback not set up", "Ten komputer · odtwarzanie nieskonfigurowane"),
    ("Connected", "Połączono"), ("Connecting…", "Łączenie…"), ("Not connected", "Nie połączono"), ("Set up", "Skonfiguruj"),
    ("Signed in as", "Zalogowano jako"), ("Spotify app", "Aplikacja Spotify"),
    ("Higher quality uses more data.", "Wyższa jakość zużywa więcej danych."),
    ("Output device", "Urządzenie wyjściowe"), ("System default ({0})", "Domyślne systemowe ({0})"),
    ("Takes effect after reconnecting.", "Działa po ponownym połączeniu."),
    ("The new name will be used after reconnecting.", "Nowa nazwa zacznie działać po ponownym połączeniu."),
    ("Shapes the sound of the built-in player.", "Kształtuje brzmienie wbudowanego odtwarzacza."),
    ("Delete preset", "Usuń preset"), ("Start with Windows", "Uruchamiaj z Windows"),
    ("Downloaded album art.", "Pobrane okładki albumów."), ("Open folder", "Otwórz folder"), ("Open log", "Otwórz dziennik"),
    ("Copies details useful in a bug report.", "Kopiuje szczegóły przydatne w zgłoszeniu błędu."), ("Update", "Aktualizuj"),
    ("Library", "Biblioteka"), ("Collapse library", "Zwiń bibliotekę"), ("Expand library", "Rozwiń bibliotekę"), ("Grid", "Siatka"), ("List", "Lista"),
    ("Single", "Singiel"), ("Volume normalisation", "Normalizacja głośności"),
    ("Songs play at a similar loudness.", "Utwory grają z podobną głośnością."),
    ("No silence between songs.", "Bez ciszy między utworami."),
    ("Similar songs play when the list ends.", "Po końcu listy grają podobne utwory."),
    ("Song lists", "Listy utworów"), ("Playlists and Liked Songs saved for fast opening.", "Playlisty i Polubione zapisane do szybkiego otwierania."),
    ("Listening history", "Historia słuchania"), ("Songs played on this computer.", "Utwory odtwarzane na tym komputerze."),
    ("Covers", "Okładki"), ("Audio cache", "Pamięć podręczna dźwięku"),
    ("Recently played audio, so it starts without waiting.", "Ostatnio grany dźwięk, żeby startował bez czekania."),
];

/// Komunikaty z Rusta: tłumaczony jest początek, szczegóły zostają.
const PL_ERRORS: &[(&str, &str)] = &[
    ("Session expired, please sign in again.", "Sesja wygasła, zaloguj się ponownie."),
    ("Client ID has 32 characters (digits and letters a-f).", "Client ID to 32 znaki (cyfry i litery a-f)."),
    ("Cannot reach Spotify", "Brak połączenia ze Spotify"),
    ("Spotify rejected the sign-in", "Spotify odrzucił logowanie"),
    ("Spotify did not grant access", "Spotify nie przyznał dostępu"),
    ("Sign-in cancelled.", "Logowanie anulowane."),
    ("Timed out waiting for the browser sign-in.", "Minął czas na zalogowanie w przeglądarce."),
    ("Could not open the browser", "Nie udało się otworzyć przeglądarki"),
    ("Could not save the sign-in", "Nie udało się zapisać logowania"),
    ("Could not save settings", "Nie udało się zapisać ustawień"),
    ("429: Spotify rate limit.", "429: Limit zapytań Spotify."),
    ("Spotify is not responding.", "Spotify nie odpowiada."),
    ("The player could not connect to Spotify", "Odtwarzacz nie połączył się ze Spotify"),
    ("The player did not respond within 30 s.", "Odtwarzacz nie odpowiedział w 30 s."),
    ("The player is not running", "Odtwarzacz nie działa"),
    ("This Soloist version has expired", "Ta wersja Soloista wygasła. Pobierz go ponownie w ustawieniach."),
    ("Download Soloist first.", "Najpierw pobierz Soloista."),
    ("Add your Soloist key in Settings first.", "Najpierw dodaj klucz Soloist w ustawieniach."),
    ("Paste the key exactly as Spotify shows it.", "Wklej klucz dokładnie tak, jak pokazuje go Spotify."),
    ("Soloist did not accept the key.", "Soloist nie przyjął klucza."),
    ("Soloist did not respond within 15 s.", "Soloist nie odpowiedział w 15 s."),
    ("Soloist is not running.", "Soloist nie działa."),
    ("Soloist is not paired yet.", "Soloist nie jest jeszcze sparowany. Dokończ konfigurację w ustawieniach."),
    ("Spotify does not see Soloist yet.", "Spotify jeszcze nie widzi Soloista. Spróbuj za chwilę."),
    ("The player is restarting", "Odtwarzacz uruchamia się ponownie"),
];

fn polish() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&str, &str>> = OnceLock::new();
    MAP.get_or_init(|| PL.iter().copied().collect())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Pl,
}

impl Lang {
    pub fn from_code(code: &str) -> Self {
        if code == "pl" { Self::Pl } else { Self::En }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Pl => "pl",
        }
    }

    pub fn t(self, key: &'static str) -> &'static str {
        match self {
            Self::Pl => polish().get(key).copied().unwrap_or(key),
            Self::En => key,
        }
    }

    /// Tekst z miejscami `{0}`, `{1}`… do uzupełnienia.
    pub fn f(self, key: &'static str, args: &[&dyn std::fmt::Display]) -> String {
        let mut text = self.t(key).to_string();
        for (i, arg) in args.iter().enumerate() {
            text = text.replace(&format!("{{{i}}}"), &arg.to_string());
        }
        text
    }

    pub fn error(self, message: &str) -> String {
        if self == Self::Pl
            && let Some((en, pl)) = PL_ERRORS.iter().find(|(en, _)| message.starts_with(en))
        {
            return format!("{pl}{}", &message[en.len()..]);
        }
        message.to_string()
    }

    /// Liczba z odstępami między tysiącami, jak w języku interfejsu.
    pub fn number(self, n: u64) -> String {
        let digits = n.to_string();
        let sep = if self == Self::Pl { '\u{a0}' } else { ',' };
        let mut out = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(sep);
            }
            out.push(c);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_and_errors() {
        assert_eq!(Lang::Pl.f("{0} songs", &[&12]), "12 utw.");
        assert_eq!(Lang::En.f("Added to: {0}", &[&"Mix"]), "Added to: Mix");
        assert_eq!(Lang::Pl.error("Cannot reach Spotify: timeout"), "Brak połączenia ze Spotify: timeout");
        assert_eq!(Lang::En.number(1234567), "1,234,567");
    }
}

