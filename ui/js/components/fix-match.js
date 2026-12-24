// Search TMDB and pick the right title by hand.

import { api, errorMessage } from '../api.js';
import { button, h } from '../dom.js';
import { tmdbResults } from './tmdb-results.js';
import { toast } from './toast.js';

export function openFixMatch(title, onDone) {
  const opener = document.activeElement?.dataset?.focusKey;
  let saving = false;
  let debounce;

  const input = h('input', {
    class: 'field',
    type: 'text',
    value: title.title,
    'aria-label': 'Search TMDB',
    spellcheck: false,
    autocomplete: 'off',
    onInput: () => {
      clearTimeout(debounce);
      debounce = setTimeout(search, 300);
    },
    onKeydown: (event) => {
      if (event.key !== 'Enter') return;
      event.preventDefault();
      clearTimeout(debounce);
      search();
    },
  });
  const results = tmdbResults({ current: title.tmdb_id, onChoose: choose });
  const search = () => {
    const query = input.value.trim();
    if (query) results.search(title.kind, query);
  };

  const what = title.kind === 'show' ? 'series' : 'movie';
  const dialog = h(
    'dialog',
    { class: 'dialog', 'aria-label': 'Fix match' },
    h('h2', { text: 'Fix match' }),
    h('p', {
      class: 'dialog-intro',
      text: `Wrong poster or details? Search TMDB and pick the right ${what}.`,
    }),
    input,
    results.status,
    results.list,
    h(
      'div',
      { class: 'dialog-foot' },
      button('Cancel', { variant: 'btn-quiet btn-sm', onClick: () => dialog.close() }),
    ),
  );

  async function choose(match) {
    if (saving) return;
    saving = true;
    dialog.classList.add('busy');
    results.say('Fetching details…');
    try {
      await api.fixMatch(title.id, match.tmdb_id);
      toast('Match updated.');
      dialog.close();
      onDone();
    } catch (error) {
      results.say(errorMessage(error), true);
    } finally {
      saving = false;
      dialog.classList.remove('busy');
    }
  }

  dialog.addEventListener('close', () => {
    clearTimeout(debounce);
    results.cancel();
    dialog.remove();
    // The button that opened the dialog may have been rebuilt meanwhile.
    if (opener) {
      document.querySelector(`[data-focus-key="${opener}"]`)?.focus({ preventScroll: true });
    }
  });
  document.body.append(dialog);
  dialog.showModal();
  input.select();
  search();
}
