// "Pick the right one": other titles as posters, a search, and the name as typed.

import { api, errorMessage } from '../api.js';
import { artwork, h, icon } from '../dom.js';
import { state } from '../state.js';

const KINDS = [
  ['movie', 'Movie'],
  ['show', 'TV show'],
];
const MOST = 12;
const PAUSE_MS = 300;

/** `Our Wedding (2019)` or `Our Wedding 2019`. */
function typedTitle(text) {
  const found = /^(.+?)[\s.]*(?:\(((?:19|20)\d\d)\)|\b((?:19|20)\d\d))$/.exec(text);
  const year = Number(found?.[2] ?? found?.[3]) || null;
  return found ? { title: found[1].trim(), year } : { title: text, year: null };
}

/**
 * `item` comes from `list_review`. `onChoose({ kind, title, year, tmdbId })` is
 * called with the choice and `onKind(kind)` when the other kind is wanted.
 */
export function titlePicker(item, { onChoose, onKind, focusKey }) {
  let kind = item.kind;
  let request = 0;
  let debounce;
  // The name in the file may find nothing where the guess does.
  let fallback = item.tmdb_id !== null && item.title !== item.search ? item.title : null;

  const status = h('p', { class: 'field-status', role: 'status' });
  const list = h('ul', { class: 'choices', dataset: { navGroup: 'grid' } });
  const say = (text, error = false) => {
    status.textContent = text;
    status.classList.toggle('error', error);
    status.hidden = !text;
  };

  const choice = (art, title, sub, chosen) =>
    h(
      'li',
      {},
      h(
        'button',
        {
          type: 'button',
          class: 'choice',
          dataset: { navItem: '' },
          onClick: () => onChoose({ kind, ...chosen }),
        },
        art,
        h('b', { text: title }),
        h('span', { text: sub }),
      ),
    );
  const found = (match) =>
    choice(
      artwork(match.poster_url, match.title, { caption: false, remote: true }),
      match.title,
      String(match.year ?? 'Year unknown'),
      { title: match.title, year: match.year, tmdbId: match.tmdb_id },
    );
  /** For home-made videos and anything else that TMDB does not have. */
  const typed = () => {
    const text = input.value.trim();
    if (!text) return [];
    const plain = h('span', { class: 'choice-plain' }, icon('plus'));
    return [choice(plain, `“${text}”`, 'Use this name', { ...typedTitle(text), tmdbId: null })];
  };

  async function search() {
    const now = ++request;
    const query = input.value.trim();
    if (!query) {
      list.replaceChildren();
      say('Type a title to search for.');
      return;
    }
    if (!state.settings.has_tmdb_key) {
      list.replaceChildren(...typed());
      say('Add a TMDB key in Settings to see posters here. You can still type a name.');
      return;
    }
    say('Searching…');
    try {
      const matches = await api.tmdbSearch(kind, query);
      if (now !== request) return;
      if (!matches.length && fallback) {
        input.value = fallback;
        fallback = null;
        search();
        return;
      }
      fallback = null;
      // The guess itself is shown above, where it can be confirmed.
      const others = matches.filter((m) => kind !== item.kind || m.tmdb_id !== item.tmdb_id);
      say(others.length ? '' : `Nothing ${matches.length ? 'else ' : ''}found. Try another title.`);
      list.replaceChildren(...others.slice(0, MOST).map(found), ...typed());
    } catch (error) {
      if (now !== request) return;
      list.replaceChildren(...typed());
      say(errorMessage(error), true);
    }
  }

  const input = h('input', {
    class: 'field',
    type: 'text',
    value: item.search,
    'aria-label': 'Search for a title',
    placeholder: 'Search for a title',
    spellcheck: false,
    autocomplete: 'off',
    dataset: { focusKey },
    onInput: () => {
      clearTimeout(debounce);
      debounce = setTimeout(search, PAUSE_MS);
    },
    onKeydown: (event) => {
      if (event.key !== 'Enter') return;
      event.preventDefault();
      clearTimeout(debounce);
      search();
    },
  });

  const kinds = KINDS.map(([value, text]) =>
    h('button', {
      type: 'button',
      role: 'radio',
      text,
      onClick: () => {
        if (kind === value) return;
        kind = value;
        paintKind();
        onKind(kind);
        search();
      },
    }),
  );
  function paintKind() {
    kinds.forEach((el, i) => el.setAttribute('aria-checked', String(KINDS[i][0] === kind)));
  }
  paintKind();
  search();

  return {
    el: h(
      'div',
      { class: 'picker' },
      h(
        'div',
        { class: 'picker-bar' },
        h('span', { class: 'picker-search' }, icon('search'), input),
        h('div', { class: 'seg', role: 'radiogroup', 'aria-label': 'Kind' }, kinds),
      ),
      status,
      list,
    ),
    destroy() {
      clearTimeout(debounce);
      request += 1;
    },
  };
}
