# VOE Browser / Downloader

Ein kleiner eigener Browser mit eingebautem Video-Downloader, geschrieben in Rust mit [wry](https://github.com/tauri-apps/wry) und [tao](https://github.com/tauri-apps/tao). Surfen, Player wird erkannt, ein Klick auf **Download**, fertig.

**[⬇ Download für macOS (Apple Silicon)](https://github.com/OnlyDeko/VOE-Browser/releases/latest)** · ab macOS 27, ffmpeg und yt-dlp sind schon drin

**[⬇ Download für Windows](https://github.com/OnlyDeko/VOE-Browser/releases/latest/download/voe-browser.exe)** · braucht nur WebView2 (auf Windows 10/11 vorinstalliert); yt-dlp und ffmpeg lädt der Browser beim ersten Start selbst in seinen eigenen Ordner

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
brew install rustup ffmpeg
"$(brew --prefix rustup)/bin/rustup" default stable
mkdir -p vendor
curl -L -o vendor/yt-dlp_macos https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos
PATH="$(brew --prefix rustup)/bin:$PATH" ./build-mac.sh
```

Die DMG enthält [ffmpeg](https://ffmpeg.org) (GPL, aus Homebrew) und [yt-dlp](https://github.com/yt-dlp/yt-dlp). Sie liegt danach in `dist-mac/`. Gebaut und gestartet wurde sie auf Apple Silicon. Sie ist nicht notarisiert.

Globales Kürzel auf dem Mac: **Control+Option+V** oder **Command+Option+V** (aktuelle Seite aus VOE Browser, Safari, Chrome, Edge oder Brave, sonst Link aus der Zwischenablage).

## Windows

Mit globalem Kürzel Strg+Alt+V. Die `.exe` baut GitHub Actions (Workflow `Windows-Build`). Sie wurde bisher nur gebaut, nicht auf einem Windows-Rechner getestet.

```bash
cargo build --release
```

## Herkunft und Lizenz

© 2027 OnlyDeko. VOE Browser ist freie Software unter der [GNU GPL Version 3](LICENSE): nutzen, ändern und weitergeben ist erlaubt, Weitergaben müssen unter derselben Lizenz mit Quellcode erfolgen. Ohne jede Gewährleistung.

Die Quellenerkennung und Teile der Download-Logik sind eine Rust-Portierung von [p4ul17/voe-dl](https://github.com/p4ul17/voe-dl). Die mitgelieferten oder nachgeladenen Programme ffmpeg und yt-dlp haben ihre eigenen Lizenzen.

## Hinweis

Lade nur Inhalte herunter, für die du die Rechte oder eine Erlaubnis hast.
