# Changelog

All notable changes to Popcorn are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- **Check files:** after a scan, a small note tells you if Popcorn is not sure about something. You
  can confirm its guess, pick the right movie or show, type an episode number, or take a video that
  is neither out of the library. One answer can cover a whole folder. Answers are kept and win over
  every later scan. It works without a TMDB key, and is also in Settings > Library.

### Fixed

- A movie no longer gets the poster and details of another one with the same name: the year has to
  agree. Titles that have a year in their name are found too.
- Episodes numbered in another order than on TMDB get the right name and picture, if the file has
  the name of the episode.
- On a Mac, the keyboard keeps working after leaving full screen. Before, keys such as `Esc` and
  `Space` did nothing until you clicked.
- Home no longer blinks while posters and details are being fetched.
- One show no longer appears as two when some of its files are named differently or start with an
  uploader's tag. Libraries that are already split are repaired by the next scan. Watch progress,
  player choices and matches you fixed yourself are kept.
- A show and its remake with the same name are no longer mixed into one.
- Many more ways to name a file are understood, such as `Show E01`, `Show Season 1 Episode 2`,
  `Show 1 × 7`, `[Group] Show - 05` and plain numbers in a season folder. Episodes like these no
  longer show up as movies.
- Movie names no longer keep words such as `UNRATED`, `IMAX EDITION` or the name of a website.

### Changed

- The seasons on a show's page are now in a dropdown, so many seasons or long names no longer fill
  the page.
- Before an update changes the library, a copy is kept next to it as `popcorn-before-update.db`.

## [0.3.0] - 2026-12-23

### Added

- **Remembered tracks:** the audio and subtitle choice is kept for each movie or show, including
  "subtitles off". Settings > Playback sets the languages for titles you haven't chosen yet.
- **Sync:** move subtitles or audio earlier or later in 0.1 s steps. Remembered for each video.
- **Subtitle style:** size, color, background and position, in the player and in Settings.
- **Chapters:** marks on the seek bar with their names, a chapter list, and keys to jump.
- **Skip Intro and Skip Credits:** each can be off, a button, or automatic. They use named
  chapters, or an intro and credits you mark once for a season.
- **Episode list** inside the player, with season picker, images and progress.
- **Seek previews:** a small picture of the video under the pointer on the seek bar.
- **Autoplay next episode** switch.
- **Windows (x64) support**, with `.exe` and `.msi` installers. Contributed by
  [@Ehashan](https://github.com/Ehashan). Seek previews and media keys are macOS only for now.

### Changed

- The next-episode card shows the episode's image, appears when the credits start if they are
  known, and plays the next episode only at the real end, so scenes after the credits are not
  cut off.
- Leaving an episode during its credits for the next one marks it watched.

### Fixed

- Windows: closing a video no longer leaves the library stuck in fullscreen. <kbd>F11</kbd> and
  <kbd>Esc</kbd> now work there too.
- <kbd>Enter</kbd> in the player goes in and out of fullscreen when there is nothing to skip.
- The player no longer jumps sideways while the episode list opens.
- Subtitles no longer rest lower after the player controls have been shown once.

## [0.2.1] - 2026-11-28

### Added

- README with screenshots, installation steps, a usage guide and keyboard shortcuts.
- Contributing guide, security policy, code of conduct, and issue and pull request templates.
- Full reference of commands, events and data types in `docs/API.md`.
- Rust crate licenses in `docs/THIRD_PARTY.md`.
- **Media keys and Now Playing:** the play/pause key, headphone controls and the Control Center
  widget control playback, which shows the title, episode, poster and progress.
- **Menu bar** with Settings, Rescan Library, navigation, a Playback menu, theme switching, and the
  standard Edit and Window menus.

### Changed

- The player's controls and title now hide when the mouse rests, also while paused, and at once
  when the mouse leaves the window. Subtitles move up while the controls are shown.
- The DMG opens a styled install window: drag Popcorn onto Applications, with first-launch help.
- A simpler welcome screen: choose or drop the media folder, watch the scan, and add a TMDB key
  only if you want to.
- On Home, the featured text no longer runs into the film strip in smaller windows.
- On Home, a long title with a colon shows its subtitle on a smaller line underneath, and long
  titles get a smaller size instead of being cut off. Turn it off in Settings > Appearance.
- Settings are grouped into cards, with a switch for the split titles.

## [0.1.0] - 2026-11-26

First public release.

### Added

- **Library:** pick a media folder; Popcorn finds movies and episodes, groups episodes into shows
  and seasons, and watches the folder for changes. Files are never copied, moved or renamed.
- **File name parsing** for common naming styles, including release names, `S01E02`, `1x02`
  and `Season N` folders.
- **TMDB metadata:** posters, backdrops, ratings, genres, overviews, cast, directors and episode
  details, cached on disk so the library works offline. Accepts an API key or a read access
  token.
- **Fix match** to link a title to the correct TMDB entry, and refreshing of metadata.
- **Home screen** with a featured title and a Continue watching row; Movies and TV Shows
  screens with sorting and genre and watched filters.
- **Search** across titles, cast and episode names (<kbd>⌘</kbd> <kbd>K</kbd>).
- **Built-in player** based on libmpv, embedded in the main window, with a fallback window. Audio
  track and subtitle selection, external subtitle files, fullscreen, and keyboard shortcuts.
- **Watch progress:** resume where you left off, play the next episode, and automatic or manual
  watched state.
- **Dark and light themes.**
- Slim libmpv build from pinned, checksummed sources; a DMG under 50 MB for Apple Silicon and
  macOS 13 or newer; and a GitHub Actions release workflow.

[Unreleased]: https://github.com/dizzpy/Popcorn/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/dizzpy/Popcorn/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/dizzpy/Popcorn/compare/v0.1.0...v0.2.1
[0.1.0]: https://github.com/dizzpy/Popcorn/releases/tag/v0.1.0
