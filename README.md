# VOE Browser / Downloader

Ein kleiner eigener Browser mit eingebautem Video-Downloader, geschrieben in Rust mit [wry](https://github.com/tauri-apps/wry) und [tao](https://github.com/tauri-apps/tao). Surfen, Player wird erkannt, ein Klick auf **Download**, fertig.

**[⬇ Download für macOS (Apple Silicon)](https://github.com/OnlyDeko/VOE-Browser/releases/latest)** · braucht zusätzlich `brew install yt-dlp ffmpeg`

![Browseransicht](docs/browser.jpg)

*Im Bild: ein Wikipedia-Artikel (CC BY-SA 4.0).*

## Downloads

Links einfügen (auch mehrere auf einmal) oder direkt auf der Seite den grünen Download-Knopf drücken. Mit Fortschritt, Tempo und Restzeit, mehreren parallelen Downloads, sauberen Dateinamen und einem Ordner pro Serie.

![Download-Ansicht](docs/downloads.jpg)

## Favoriten

Stern neben der Adresse anklicken, dann liegt die Seite als Kachel auf der Startseite.

![Favoriten](docs/favoriten.jpg)

## Einstellungen

Eigene Startseite und die Wahl, ob beim Start die Download-Ansicht offen ist.

![Einstellungen](docs/einstellungen.jpg)

## Selber bauen (macOS)

Du brauchst die Xcode Command Line Tools und Homebrew.

```bash
brew install rustup yt-dlp ffmpeg
"$(brew --prefix rustup)/bin/rustup" default stable
PATH="$(brew --prefix rustup)/bin:$PATH" ./build-mac.sh
```

Die DMG liegt danach in `dist-mac/`. Gebaut und gestartet wurde sie auf Apple Silicon. Sie ist nicht notarisiert.

## Windows

Der Code enthält auch den Windows-Teil (WebView2, globales Kürzel Strg+Alt+V). Nach der Mac-Anpassung wurde er noch nicht wieder unter Windows gebaut.

## Herkunft und Lizenz

Die Quellenerkennung und Teile der Download-Logik sind eine Rust-Portierung von [p4ul17/voe-dl](https://github.com/p4ul17/voe-dl). Lizenz: [GPL-3.0](LICENSE).

## Hinweis

Lade nur Inhalte herunter, für die du die Rechte oder eine Erlaubnis hast.
