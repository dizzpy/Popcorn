// Settings: a list of sections on the left, one pane at a time on the right.

import { api, errorMessage } from '../api.js';
import { button, h, icon } from '../dom.js';
import { APP_CONTROLS_FULLSCREEN, MOD_KEY, SHIFT_KEY, THIS_COMPUTER } from '../platform.js';
import { pref, setPref } from '../prefs.js';
import { state } from '../state.js';
import { currentTheme, setTheme, THEME_CHANGED } from '../theme.js';
import { attempt, toast } from '../components/toast.js';
import { keyField } from '../components/key-field.js';
import { subtitleStyleControls } from '../components/subtitle-style.js';

const ATTRIBUTION = 'This product uses the TMDB API but is not endorsed or certified by TMDB.';

/**
 * TMDB LOGO SLOT.
 * TMDB's attribution rules ask for their official logo. It is not shipped or
 * drawn here: download the approved asset from themoviedb.org (About > Logos
 * and Attribution) and save it as ui/img/tmdb-logo.svg. Until that file loads,
 * a plain text badge is shown.
 */
function tmdbLogo() {
  const badge = h('span', { class: 'tmdb-mark', text: 'TMDB' });
  const logo = h('img', { class: 'tmdb-logo', alt: 'TMDB logo' });
  logo.addEventListener('load', () => badge.replaceWith(logo));
  logo.src = 'img/tmdb-logo.svg';
  return badge;
}

const SECTIONS = [
  { id: 'appearance', label: 'Appearance', icon: 'sun' },
  { id: 'playback', label: 'Playback', icon: 'play' },
  { id: 'library', label: 'Library', icon: 'folder' },
  { id: 'metadata', label: 'Metadata', icon: 'wand' },
  { id: 'shortcuts', label: 'Shortcuts', icon: 'keyboard' },
  { id: 'about', label: 'About', icon: 'info' },
];
const sectionOf = (id) => SECTIONS.find((section) => section.id === id);

/** macOS has its own key for this. */
const FULLSCREEN_KEYS = APP_CONTROLS_FULLSCREEN ? [['Full screen', ['F11']]] : [];

/** The keys the app really handles: main.js, views/player.js and platform/macos/menu.rs. */
const SHORTCUTS = [
  [
    'Library',
    [
      ['Search', [MOD_KEY, 'K']],
      ['Home, Movies, TV Shows', [MOD_KEY, '1 2 3']],
      ['Go back', ['Esc']],
      ...FULLSCREEN_KEYS,
      ['Open settings', [MOD_KEY, ',']],
      ['Rescan library', [MOD_KEY, 'R']],
      ['Switch theme', [SHIFT_KEY, MOD_KEY, 'L']],
      ['Next or previous featured title', ['←', '→'], 'On Home, near the top.'],
    ],
  ],
  [
    'Player',
    [
      ['Play or pause', ['Space']],
      ['Back or forward 10 seconds', ['←', '→']],
      ['Back or forward 1 minute', [SHIFT_KEY, '←', '→']],
      ['Volume up or down', ['↑', '↓']],
      ['Mute', ['M']],
      [
        'Full screen',
        APP_CONTROLS_FULLSCREEN ? ['F', '↩', 'F11'] : ['F', '↩'],
        '↩ skips instead while the Skip button is showing.',
      ],
      ['Next subtitle track', ['S']],
      ['Next audio track', ['A']],
      ['Subtitles earlier or later', ['Z', 'X'], 'In steps of 0.1 seconds.'],
      ['Audio earlier or later', [SHIFT_KEY, 'Z', 'X'], 'In steps of 0.1 seconds.'],
      ['Previous or next chapter', ['[', ']']],
      ['Skip the intro or credits', ['↩'], 'While the Skip button is showing.'],
      ['Episode list', ['E'], 'For TV shows.'],
      ['Next episode', ['N']],
      ['Leave full screen, then close the player', ['Esc']],
    ],
  ],
];

const card = (...rows) => h('div', { class: 'set-card' }, rows);

/** A row: text on the left, controls on the right. */
function row(label, note, ...controls) {
  const text = typeof note === 'string' ? h('p', { class: 'set-note', text: note }) : note;
  return h(
    'div',
    { class: 'set-row' },
    h('div', { class: 'set-text' }, h('b', { text: label }), text),
    controls.length > 0 && h('div', { class: 'set-controls' }, controls),
  );
}

/** Briefly shows "Saved" in a pane's heading. */
function savedBadge() {
  const el = h('span', { class: 'set-saved', 'aria-live': 'polite' }, icon('check'), 'Saved');
  let timer;
  return {
    el,
    flash() {
      el.classList.add('show');
      clearTimeout(timer);
      timer = setTimeout(() => el.classList.remove('show'), 1400);
    },
  };
}

function pane(section, ...children) {
  return h(
    'section',
    {
      class: 'set-pane',
      id: `set-${section.id}`,
      role: 'tabpanel',
      'aria-labelledby': `set-tab-${section.id}`,
    },
    children,
  );
}

const paneHead = (title, extra) => h('div', { class: 'set-pane-head' }, h('h2', { text: title }), extra);

/** The Dark / Light switch. `destroy` stops it following the header button. */
function themePicker(saved) {
  const choices = ['dark', 'light'].map((theme) =>
    h('button', {
      type: 'button',
      role: 'radio',
      text: theme === 'dark' ? 'Dark' : 'Light',
      dataset: { value: theme, focusKey: `settings:theme-${theme}` },
      onClick: () => {
        if (theme === currentTheme()) return;
        setTheme(theme);
        saved.flash();
      },
    }),
  );
  const paint = () => {
    for (const choice of choices) {
      choice.setAttribute('aria-checked', String(choice.dataset.value === currentTheme()));
    }
  };
  window.addEventListener(THEME_CHANGED, paint);
  paint();
  return {
    el: h('div', { class: 'seg', role: 'radiogroup', 'aria-label': 'Theme' }, choices),
    destroy: () => window.removeEventListener(THEME_CHANGED, paint),
  };
}

/** An on/off switch. `onChange` gets the new value. */
function toggle(label, on, focusKey, onChange) {
  const el = h('button', {
    type: 'button',
    class: 'switch',
    role: 'switch',
    'aria-label': label,
    dataset: { focusKey },
    onClick: () => {
      const next = el.getAttribute('aria-checked') !== 'true';
      el.setAttribute('aria-checked', String(next));
      onChange(next);
    },
  });
  el.setAttribute('aria-checked', String(on));
  return el;
}

const SAMPLE = ['The Lord of the Rings', 'The Return of the King'];

function splitTitles(saved) {
  const preview = h('div', { class: 'set-preview-title' });
  const paint = (on) => {
    preview.replaceChildren(
      ...(on ? [SAMPLE[0], h('span', { text: SAMPLE[1] })] : [SAMPLE.join(': ')]),
    );
  };
  paint(pref('splitTitles'));
  return card(
    row(
      'Split long titles',
      'On Home, the part after a colon moves to a smaller line underneath.',
      toggle('Split long titles', pref('splitTitles'), 'settings:split-titles', (on) => {
        setPref('splitTitles', on);
        paint(on);
        saved.flash();
      }),
    ),
    h(
      'div',
      { class: 'set-preview', 'aria-hidden': 'true' },
      h('small', { text: 'Preview' }),
      preview,
    ),
  );
}

/** Languages offered as a default. A saved code outside this list is added. */
const LANGUAGE_CODES = [
  'ar', 'bn', 'cs', 'da', 'de', 'el', 'en', 'es', 'fa', 'fi', 'fr', 'he', 'hi', 'hu', 'id',
  'it', 'ja', 'ko', 'ml', 'ms', 'nl', 'no', 'pl', 'pt', 'ro', 'ru', 'si', 'sv', 'ta', 'te',
  'th', 'tr', 'uk', 'ur', 'vi', 'zh',
];

function languageNames() {
  let names = null;
  try {
    names = new Intl.DisplayNames(['en'], { type: 'language' });
  } catch {
    // The codes themselves will do.
  }
  return (code) => {
    try {
      return names?.of(code) ?? code;
    } catch {
      return code;
    }
  };
}

/**
 * A language menu. `first` lists the `[value, label]` choices that are not
 * languages; an empty value stands for null, the file's own default.
 */
function languageSelect(label, first, focusKey, onChange) {
  const name = languageNames();
  const option = ([value, text]) => h('option', { value, text });
  const languages = LANGUAGE_CODES.map((code) => [code, name(code)]).sort((a, b) =>
    a[1].localeCompare(b[1]),
  );
  const select = h(
    'select',
    {
      class: 'select',
      'aria-label': label,
      dataset: { focusKey },
      onChange: () => onChange(select.value || null),
    },
    [...first, ...languages].map(option),
  );
  return {
    el: h('span', { class: 'select-wrap' }, select),
    set(value) {
      const wanted = value ?? '';
      if (![...select.options].some((o) => o.value === wanted)) {
        select.append(option([wanted, name(wanted)]));
      }
      select.value = wanted;
    },
  };
}

/** A row of choices of which exactly one is on. */
function segmented(label, choices, focusPrefix, onChange) {
  const buttons = choices.map(([value, text]) =>
    h('button', {
      type: 'button',
      role: 'radio',
      text,
      dataset: { value, focusKey: `${focusPrefix}-${value}` },
      onClick: () => onChange(value),
    }),
  );
  return {
    el: h('div', { class: 'seg', role: 'radiogroup', 'aria-label': label }, buttons),
    set(value) {
      for (const el of buttons) {
        el.setAttribute('aria-checked', String(el.dataset.value === value));
      }
    },
  };
}

const SKIP_CHOICES = [
  ['off', 'Off'],
  ['button', 'Show button'],
  ['auto', 'Automatic'],
];

/** A sample line drawn roughly as the chosen style will look over a video. */
function subtitlePreview() {
  const line = h('span', { text: 'This is how your subtitles will look.' });
  return {
    el: h(
      'div',
      { class: 'set-preview sub-preview theme-dark', 'aria-hidden': 'true' },
      h('small', { text: 'Preview' }),
      line,
    ),
    set(style) {
      line.className = `sub-sample sub-color-${style.color} sub-bg-${style.background}`;
      line.style.setProperty('--sub-scale', String(style.size / 100));
      // As in mpv: 100 is the usual place, and 50 is halfway up.
      line.style.setProperty('--sub-raise', `${100 - style.position}%`);
    },
  };
}

/** Player settings, which Rust keeps. Each change is saved at once. */
function playbackPane(section, saved) {
  let prefs = null;
  /** Counts changes, so that an older reply never undoes a newer choice. */
  let version = 0;
  let queue = Promise.resolve();
  const body = h('div', {});
  const status = h('p', { class: 'set-note', role: 'status', text: 'Loading…' });
  const painters = [];
  const paint = () => {
    for (const painter of painters) painter(prefs);
  };

  function change(patch) {
    prefs = { ...prefs, ...patch };
    paint();
    const mine = ++version;
    const sending = prefs;
    // One save at a time, and only the latest: it carries every change.
    queue = queue.then(async () => {
      if (mine !== version) return;
      try {
        const stored = await api.playerSetPrefs(sending);
        if (mine !== version) return;
        prefs = stored;
        paint();
        saved.flash();
      } catch (error) {
        toast(errorMessage(error), { error: true });
        if (mine !== version) return;
        // Show what is really saved.
        try {
          prefs = await api.playerGetPrefs();
          paint();
        } catch {
          // The message above already says that something is wrong.
        }
      }
    });
  }

  /** Keeps `control` showing the `field` preference. */
  const follow = (field, control) => {
    painters.push((next) => control.set(next[field]));
    return control.el;
  };
  const languagePicker = (field, label, first) =>
    follow(
      field,
      languageSelect(label, first, `settings:${field}`, (value) => change({ [field]: value })),
    );
  const skipPicker = (field, label) =>
    follow(
      field,
      segmented(label, SKIP_CHOICES, `settings:${field}`, (value) => change({ [field]: value })),
    );
  const onOff = (field, label) => {
    const el = toggle(label, prefs[field], `settings:${field}`, (on) => change({ [field]: on }));
    painters.push((next) => el.setAttribute('aria-checked', String(next[field])));
    return el;
  };

  function build() {
    const preview = subtitlePreview();
    const style = subtitleStyleControls({
      style: prefs.subtitle_style,
      onChange: (next) => change({ subtitle_style: next }),
    });
    painters.push((next) => {
      style.set(next.subtitle_style);
      preview.set(next.subtitle_style);
    });
    body.replaceChildren(
      h('div', { class: 'set-group-label', text: 'Languages' }),
      card(
        row(
          'Audio language',
          'A track you pick yourself is remembered for that movie or show, and comes first.',
          languagePicker('audio_language', 'Audio language', [['', 'File default']]),
        ),
        row(
          'Subtitle language',
          'Used until you pick subtitles for a movie or show.',
          languagePicker('subtitle_language', 'Subtitle language', [
            ['', 'File default'],
            ['off', 'Off'],
          ]),
        ),
      ),
      h('div', { class: 'set-group-label', text: 'Intros, credits and episodes' }),
      card(
        row(
          'Skip intro',
          'Found from chapter names, or from marks you add in the player.',
          skipPicker('skip_intro', 'Skip intro'),
        ),
        row(
          'Skip credits',
          'A scene after the credits is never skipped over.',
          skipPicker('skip_credits', 'Skip credits'),
        ),
        row(
          'Autoplay next episode',
          'When off, the next episode waits for a click.',
          onOff('autoplay_next', 'Autoplay next episode'),
        ),
      ),
      h('div', { class: 'set-group-label', text: 'Seek bar' }),
      card(
        row(
          'Preview pictures',
          'Show a small picture of the video while pointing at the seek bar.',
          onOff('seek_previews', 'Preview pictures'),
        ),
      ),
      h('div', { class: 'set-group-label', text: 'Subtitle style' }),
      card(preview.el, h('div', { class: 'set-substyle' }, style.el)),
    );
    paint();
  }

  const ready = api.playerGetPrefs().then(
    (next) => {
      prefs = next;
      status.remove();
      build();
    },
    (error) => {
      status.className = 'set-note warn';
      status.textContent = `Could not load the playback settings. ${errorMessage(error)}`;
    },
  );

  return {
    el: pane(section, paneHead('Playback', saved.el), status, body),
    ready,
  };
}

function shortcutsPane(section) {
  const keys = (list) =>
    h(
      'span',
      { class: 'set-keys' },
      list.map((key) => h('kbd', { text: key })),
    );
  return pane(
    section,
    paneHead('Shortcuts'),
    SHORTCUTS.map(([group, items]) => [
      h('div', { class: 'set-group-label', text: group }),
      card(items.map(([label, list, note]) => row(label, note ?? null, keys(list)))),
    ]),
  );
}

export default {
  load: () => api.getSettings(),
  build(settings, ctx) {
    const saved = Object.fromEntries(SECTIONS.map((s) => [s.id, savedBadge()]));
    const folder = h('span', { class: 'path' });
    const scanNote = h('p', { class: 'set-note' });
    const keyNote = h('p', { class: 'set-note', role: 'status' });
    const theme = themePicker(saved.appearance);
    const playback = playbackPane(sectionOf('playback'), saved.playback);

    // ── TMDB key ──
    const key = keyField({
      draft: ctx.ui,
      focusPrefix: 'settings',
      hasSavedKey: () => state.settings.has_tmdb_key,
    });
    const keyEdit = h('div', { class: 'set-key-edit', id: 'set-key-edit' }, key.el);
    const keyLink = h('button', {
      type: 'button',
      class: 'link link-accent',
      text: 'Get a free TMDB API key',
      dataset: { focusKey: 'settings:link-tmdb_api' },
      onClick: () => attempt(() => api.openExternal('tmdb_api')),
    });
    keyEdit.append(keyLink);
    let editing = false;
    const keyToggle = button('Replace', {
      variant: 'btn-sm',
      dataset: { focusKey: 'settings:key-toggle' },
      'aria-controls': 'set-key-edit',
      onClick: () => {
        openEditor(!editing);
        if (editing) keyEdit.querySelector('input')?.focus();
      },
    });
    function openEditor(open) {
      editing = open;
      keyEdit.classList.toggle('open', open);
      keyToggle.setAttribute('aria-expanded', String(open));
      if (!open) {
        key.clear();
        key.say('');
      }
      paintKey();
    }
    const save = button('Save', {
      variant: 'btn-play btn-sm',
      dataset: { focusKey: 'settings:save-key' },
      onClick: async () => {
        const value = key.value();
        if (!value) {
          key.say('Paste a key first.', true);
          return;
        }
        try {
          await api.setTmdbKey(value);
          await reload();
          openEditor(false);
          toast('Key saved. Fetching anything that is missing.');
        } catch (error) {
          key.say(errorMessage(error), true);
        }
      },
    });
    key.actions.append(save);

    // Remove asks twice, so one stray click cannot drop the key.
    let armed = null;
    const removeKey = button('Remove', {
      variant: 'btn-quiet btn-sm btn-danger',
      dataset: { focusKey: 'settings:remove-key' },
      onClick: async () => {
        if (!armed) {
          removeKey.lastChild.textContent = 'Click again to remove';
          armed = setTimeout(disarm, 4000);
          return;
        }
        disarm();
        if (await attempt(() => api.setTmdbKey(''), 'TMDB key removed.')) {
          await reload().catch(() => {});
        }
      },
    });
    function disarm() {
      clearTimeout(armed);
      armed = null;
      removeKey.lastChild.textContent = 'Remove';
    }
    const removeRow = row(
      'Remove key',
      'Posters and details stop updating until you add a key again.',
      removeKey,
    );

    function paintKey() {
      const has = state.settings.has_tmdb_key;
      keyNote.classList.toggle('ok', has);
      keyNote.classList.toggle('warn', !has);
      keyNote.textContent = has
        ? 'A key is saved. Used to download posters, cast and descriptions.'
        : 'No key. Add one to get posters and details.';
      // Without a key the editor stays open: there is nothing to replace.
      if (!has && !editing) {
        editing = true;
        keyEdit.classList.add('open');
      }
      keyToggle.hidden = !has;
      keyToggle.lastChild.textContent = editing ? 'Cancel' : 'Replace';
      keyToggle.setAttribute('aria-expanded', String(editing));
      removeRow.hidden = !has;
    }

    const show = (next) => {
      state.settings = next;
      folder.textContent = next.media_folder ?? 'No folder chosen';
      folder.title = next.media_folder ?? '';
      const when = state.lastScan?.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
      scanNote.textContent = [
        when && `Last scanned at ${when}.`,
        'New files are added automatically while Popcorn is open.',
      ]
        .filter(Boolean)
        .join(' ');
      paintKey();
    };
    const reload = async () => show(await api.getSettings());

    const reviewNote = h('p', { class: 'set-note', text: 'Files that Popcorn is not sure about.' });
    api
      .listReview()
      .then(({ items }) => {
        const number = items.length;
        reviewNote.textContent = number
          ? `${number} ${number === 1 ? 'title needs' : 'titles need'} a look.`
          : 'Nothing needs a look right now.';
      })
      .catch(() => {});

    const action = (label, focus, run, success, props = {}) => {
      const el = button(label, {
        variant: 'btn-sm',
        ...props,
        dataset: { focusKey: `settings:${focus}` },
        onClick: async () => {
          el.disabled = true;
          el.setAttribute('aria-busy', 'true');
          await attempt(run, success);
          el.removeAttribute('aria-busy');
          el.disabled = false;
        },
      });
      return el;
    };
    const external = (label, target, props = {}) =>
      button(label, {
        variant: 'btn-sm',
        ...props,
        dataset: { focusKey: `settings:link-${target}` },
        onClick: () => attempt(() => api.openExternal(target)),
      });

    const changeFolder = button('Change folder', {
      icon: 'folder',
      variant: 'btn-sm',
      dataset: { focusKey: 'settings:folder' },
      onClick: async () => {
        try {
          if (await api.pickMediaFolder()) {
            await reload();
            saved.library.flash();
            toast('Media folder changed. Scanning…');
          }
        } catch (error) {
          toast(errorMessage(error), { error: true });
        }
      },
    });

    // ── Panes ──
    const panes = {
      appearance: pane(
        sectionOf('appearance'),
        paneHead('Appearance', saved.appearance.el),
        card(row('Theme', 'The video player always stays dark.', theme.el)),
        splitTitles(saved.appearance),
      ),
      playback: playback.el,
      library: pane(
        sectionOf('library'),
        paneHead('Library', saved.library.el),
        card(
          row('Media folder', folder, changeFolder),
          row(
            'Rescan library',
            scanNote,
            action('Rescan now', 'rescan', () => api.rescan(), 'Rescan started.', {
              icon: 'refresh',
            }),
          ),
          row(
            'Check files',
            reviewNote,
            button('Open', {
              variant: 'btn-sm',
              dataset: { focusKey: 'settings:review' },
              onClick: () => ctx.navigate('review'),
            }),
          ),
        ),
      ),
      metadata: pane(
        sectionOf('metadata'),
        paneHead('Metadata', saved.metadata.el),
        card(row('TMDB API key', keyNote, keyToggle), keyEdit, removeRow),
        card(
          row(
            'Refresh all metadata',
            'Download details and artwork again for every title. Titles you fixed by hand keep their match.',
            action(
              'Refresh',
              'refresh-all',
              () => api.refreshAllMetadata(),
              'Refreshing metadata in the background.',
              { icon: 'refresh' },
            ),
          ),
          row(
            'Image cache',
            `Posters and backdrops stored on ${THIS_COMPUTER}.`,
            action(
              'Clear cache',
              'clear-cache',
              () => api.clearImageCache(),
              'Image cache cleared. Images will download again.',
              { variant: 'btn-quiet btn-sm' },
            ),
          ),
        ),
      ),
      shortcuts: shortcutsPane(sectionOf('shortcuts')),
      about: pane(
        sectionOf('about'),
        paneHead('About'),
        card(
          h(
            'div',
            { class: 'set-about' },
            h('span', { class: 'set-about-logo', 'aria-hidden': 'true' }, appLogo()),
            h(
              'div',
              {},
              h('b', { text: 'Popcorn' }),
              h('p', {
                text: [
                  state.version && `Version ${state.version}.`,
                  'Free and open source under GPL-3.0. Playback by mpv.',
                ]
                  .filter(Boolean)
                  .join(' '),
              }),
            ),
          ),
          row(
            'Source code',
            'Read the code, follow releases or contribute.',
            external('GitHub', 'github'),
          ),
          row(
            'Welcome screen',
            'See the first-launch setup again. Your library isn’t changed.',
            button('Show', {
              variant: 'btn-quiet btn-sm',
              dataset: { focusKey: 'settings:welcome' },
              onClick: () => ctx.navigate('onboarding'),
            }),
          ),
        ),
        card(
          h(
            'div',
            { class: 'set-row attribution' },
            tmdbLogo(),
            h(
              'p',
              { class: 'set-note' },
              `${ATTRIBUTION} `,
              h('button', {
                type: 'button',
                class: 'link link-accent',
                text: 'themoviedb.org',
                dataset: { focusKey: 'settings:link-tmdb' },
                onClick: () => attempt(() => api.openExternal('tmdb')),
              }),
            ),
          ),
        ),
      ),
    };

    // ── Section list ──
    const tabs = SECTIONS.map((section, i) =>
      h(
        'button',
        {
          type: 'button',
          class: 'set-tab',
          role: 'tab',
          id: `set-tab-${section.id}`,
          'aria-controls': `set-${section.id}`,
          dataset: { focusKey: `settings:tab-${section.id}` },
          onClick: () => open(section.id),
          // Up and down move between sections, like a macOS sidebar.
          onKeydown: (event) => {
            const step = { ArrowDown: 1, ArrowUp: -1, ArrowRight: 1, ArrowLeft: -1 }[event.key];
            const to = { Home: 0, End: SECTIONS.length - 1 }[event.key];
            if (step === undefined && to === undefined) return;
            event.preventDefault();
            const next = SECTIONS[to ?? (i + step + SECTIONS.length) % SECTIONS.length];
            open(next.id);
            tabs[SECTIONS.indexOf(next)].focus();
          },
        },
        icon(section.icon),
        section.label,
      ),
    );

    function open(id) {
      if (!panes[id]) id = SECTIONS[0].id;
      ctx.ui.section = id;
      SECTIONS.forEach((section, i) => {
        const on = section.id === id;
        tabs[i].setAttribute('aria-selected', String(on));
        tabs[i].tabIndex = on ? 0 : -1;
        panes[section.id].hidden = !on;
      });
    }

    const el = h(
      'div',
      { class: 'page settings' },
      h(
        'aside',
        { class: 'set-side' },
        h('h1', { class: 'set-title', text: 'Settings' }),
        h(
          'nav',
          { role: 'tablist', 'aria-label': 'Settings sections', 'aria-orientation': 'vertical' },
          tabs,
        ),
      ),
      h('div', { class: 'set-panes' }, Object.values(panes)),
    );
    show(settings);
    open(ctx.ui.section);

    // Updated in place so that a half-typed key survives library refreshes.
    return {
      el,
      // Lets the focus return to a playback control once it exists.
      ready: () => playback.ready,
      update: show,
      destroy: () => {
        theme.destroy();
        clearTimeout(armed);
      },
    };
  },
};

/** The header's logo, reused so there is one drawing of it. */
function appLogo() {
  return document.querySelector('#topbar .logo')?.cloneNode(true) ?? '';
}
