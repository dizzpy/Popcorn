// The result list of a TMDB search in a dialog.

import { api, errorMessage } from '../api.js';
import { artwork, h } from '../dom.js';

/** `current` is the id of the match in use. */
export function tmdbResults({ current = null, onChoose }) {
  let request = 0;
  const status = h('p', { class: 'field-status', role: 'status' });
  const list = h('ul', { class: 'matches' });

  const say = (text, error = false) => {
    status.textContent = text;
    status.classList.toggle('error', error);
  };

  const row = (kind) => (match) =>
    h(
      'li',
      {},
      h(
        'button',
        { type: 'button', class: 'match', onClick: () => onChoose(match) },
        artwork(match.poster_url, match.title, { caption: false, remote: true }),
        h(
          'span',
          {},
          h('b', { text: match.title }),
          h('span', {
            class: 'match-sub',
            text: `${match.year ?? 'Year unknown'}, ${kind === 'show' ? 'TV series' : 'Movie'}`,
          }),
        ),
        match.tmdb_id === current && h('span', { class: 'match-current', text: 'Current match' }),
      ),
    );

  return {
    status,
    list,
    say,
    /** Ignores the answer of a search that is still running. */
    cancel: () => {
      request += 1;
    },
    async search(kind, query) {
      const now = ++request;
      list.replaceChildren();
      if (!query) {
        say('');
        return;
      }
      say('Searching…');
      try {
        const matches = await api.tmdbSearch(kind, query);
        if (now !== request) return;
        say(matches.length ? '' : 'No results. Try a different title.');
        list.replaceChildren(...matches.map(row(kind)));
      } catch (error) {
        if (now === request) say(errorMessage(error), true);
      }
    },
  };
}
