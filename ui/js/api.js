// Wrappers around Tauri invoke/listen. The contract is docs/API.md:
// arguments are camelCase, returned fields are snake_case.

const tauri = () => window.__TAURI__;
const invoke = (command, args) => tauri().core.invoke(command, args);

export const listen = (event, handler) =>
  tauri().event.listen(event, ({ payload }) => handler(payload));

export const fileUrl = (path) => (path ? tauri().core.convertFileSrc(path) : null);

/** The state of the main window. */
export const appWindow = {
  isFullscreen: () => tauri().window.getCurrentWindow().isFullscreen(),
};

/** Failed commands reject with a friendly string. */
export const errorMessage = (error) =>
  typeof error === 'string' ? error : (error?.message ?? 'Something went wrong.');

export const api = {
  appInfo: () => invoke('app_info'),
  getSettings: () => invoke('get_settings'),
  pickMediaFolder: () => invoke('pick_media_folder'),
  finishOnboarding: () => invoke('finish_onboarding'),
  setTmdbKey: (key) => invoke('set_tmdb_key', { key }),
  testTmdbKey: (key) => invoke('test_tmdb_key', { key }),
  rescan: () => invoke('rescan'),
  listTitles: () => invoke('list_titles'),
  getTitle: (id) => invoke('get_title', { id }),
  continueWatching: () => invoke('continue_watching'),
  searchLibrary: (query) => invoke('search_library', { query }),
  searchEpisodes: (query) => invoke('search_episodes', { query }),
  setWatched: (fileId, watched) => invoke('set_watched', { fileId, watched }),
  setTitleWatched: (titleId, watched) => invoke('set_title_watched', { titleId, watched }),
  revealFile: (fileId) => invoke('reveal_file', { fileId }),
  openExternal: (target) => invoke('open_external', { target }),

  tmdbSearch: (kind, query) => invoke('tmdb_search', { kind, query }),
  fixMatch: (titleId, tmdbId) => invoke('fix_match', { titleId, tmdbId }),
  listReview: () => invoke('list_review'),
  reviewAccept: (titleIds) => invoke('review_accept', { titleIds }),
  /** `answer` is `{ kind, title, year, tmdbId, season, episode }`. */
  reviewAnswer: (fileIds, answer) => invoke('review_answer', { fileIds, answer }),
  reviewHide: (fileIds) => invoke('review_hide', { fileIds }),
  reviewUnhide: (paths) => invoke('review_unhide', { paths }),
  refreshTitle: (titleId) => invoke('refresh_title', { titleId }),
  refreshAllMetadata: () => invoke('refresh_all_metadata'),
  clearImageCache: () => invoke('clear_image_cache'),

  playerOpen: (fileId, startAt, finishPrevious = false) =>
    invoke('player_open', { fileId, startAt, finishPrevious }),
  playerClose: () => invoke('player_close'),
  playerTogglePause: () => invoke('player_toggle_pause'),
  playerSeek: (seconds, relative) => invoke('player_seek', { seconds, relative }),
  playerSetVolume: (volume) => invoke('player_set_volume', { volume }),
  playerToggleMute: () => invoke('player_toggle_mute'),
  playerSetAudio: (fileId, trackId) => invoke('player_set_audio', { fileId, trackId }),
  playerSetSubtitle: (fileId, trackId) => invoke('player_set_subtitle', { fileId, trackId }),
  playerAddSubtitle: (fileId) => invoke('player_add_subtitle', { fileId }),
  playerToggleFullscreen: () => invoke('player_toggle_fullscreen'),
  playerExitFullscreen: () => invoke('player_exit_fullscreen'),
  playerSetSubtitleLift: (fraction) => invoke('player_set_subtitle_lift', { fraction }),
  playerGetPrefs: () => invoke('player_get_prefs'),
  playerSetPrefs: (prefs) => invoke('player_set_prefs', { prefs }),
  playerSetSync: (fileId, kind, seconds) => invoke('player_set_sync', { fileId, kind, seconds }),
  playerSetMarker: (fileId, mark) => invoke('player_set_marker', { fileId, mark }),
  /** Resolves with an ArrayBuffer: width and height (u32 LE), then RGBA rows. */
  playerThumbnail: (fileId, seconds) => invoke('player_thumbnail', { fileId, seconds }),
};
