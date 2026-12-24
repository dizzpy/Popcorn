// The files Popcorn is not sure about: a list, and one question at a time.

import { api, errorMessage } from '../api.js';
import { artwork, button, h, icon, syncChildren } from '../dom.js';
import { markSeen } from '../components/review-notice.js';
import { titlePicker } from '../components/title-picker.js';
import { attempt, toast } from '../components/toast.js';

const count = (number, one, many = `${one}s`) => `${number} ${number === 1 ? one : many}`;
const withYear = (title, year) => (year ? `${title} (${year})` : title);
const fileIds = (items) => items.flatMap((item) => item.files.map((file) => file.file_id));

function questionFor(item) {
  if (item.reason === 'unknown') return 'What is this?';
  if (item.reason === 'unnumbered') return `Which episode of ${item.title} is this?`;
  return `Is this ${withYear(item.title, item.year)}?`;
}

/** Why Popcorn asks, in one sentence. */
function reasonFor(item) {
  const what = item.kind === 'show' ? 'show' : 'movie';
  return {
    unnumbered: 'The file is in a season folder, but its name has no episode number.',
    folder: `The file has one name and its folder has another, “${item.search}”.`,
    year: `Your file says ${item.file_year}, but this ${what} is from ${item.year ?? 'another year'}.`,
    name: `Your file is called “${item.file_title}”, which is not quite the same.`,
    several: `There is more than one ${what} with this name.`,
    obscure: `Hardly anyone knows this ${what}, so it may be another one.`,
    seasons: 'You have a season that this show does not have.',
    unknown: `No ${what} with this name was found.`,
  }[item.reason];
}

/** The short version for the list. */
const SHORT = {
  unnumbered: 'No episode number',
  folder: 'Folder has another name',
  year: 'Different year',
  name: 'Different name',
  several: 'Several with this name',
  obscure: 'Little known',
  seasons: 'Unknown season',
  unknown: 'Not found',
};

/** The value of a number field, or null if it is empty or not usable. */
function wholeNumber(field) {
  const value = Number(field.value);
  return field.value.trim() && Number.isInteger(value) && value >= 0 && value < 10000
    ? value
    : null;
}

export default {
  load: () => api.listReview(),

  build(data, ctx) {
    let items = [];
    let selected = null;
    let picker = null;
    let paintedList = null;
    let paintedDetail = null;
    let saving = false;

    const head = h('p', { class: 'page-count', role: 'status' });
    const list = h('ul', { class: 'review-list', dataset: { navGroup: 'list' } });
    const detail = h('section', { class: 'review-detail', 'aria-label': 'Selected file' });
    const board = h('div', { class: 'review' }, h('nav', { 'aria-label': 'Files to check' }, list), detail);
    const done = h('div', { class: 'empty empty-large' });
    const hidden = h('div', {});

    /** Runs an answer. The next file takes the place of the one that is done. */
    async function run(action, success) {
      if (saving) return;
      saving = true;
      detail.classList.add('busy');
      try {
        await action();
        if (success) toast(success);
      } catch (error) {
        toast(errorMessage(error), { error: true });
      } finally {
        saving = false;
        detail.classList.remove('busy');
      }
      await ctx.refresh();
      showTop();
      refocus();
    }

    /** The next question may be shorter, and starts at its top. */
    function showTop() {
      if (detail.getBoundingClientRect().top < 64) detail.scrollIntoView();
    }

    function refocus() {
      if (document.activeElement && document.activeElement !== document.body) return;
      detail.querySelector('[data-first]')?.focus({ preventScroll: true });
    }

    function select(item) {
      if (saving) return;
      selected = item;
      paintList();
      paintDetail();
      showTop();
    }

    function listRow(item) {
      const more = item.files.length - 1;
      const [file] = item.files;
      return h(
        'li',
        {},
        h(
          'button',
          {
            type: 'button',
            class: 'review-row',
            title: file.folder ? `${file.folder}/${file.filename}` : file.filename,
            'aria-current': String(item === selected),
            dataset: { navItem: '', focusKey: `review:row:${item.title_id}` },
            onClick: () => select(item),
          },
          artwork(item.poster_path, item.title, { caption: false }),
          h(
            'span',
            {},
            h('b', { text: file.filename }),
            h('small', { text: [SHORT[item.reason], more && `${more + 1} files`].filter(Boolean).join(' · ') }),
          ),
        ),
      );
    }

    /** The season and episode, asked for when the file does not say them. */
    function numberFields(item, together) {
      const field = (value, name) =>
        h('input', {
          class: 'field',
          type: 'number',
          min: 0,
          max: 9999,
          step: 1,
          value,
          dataset: { focusKey: `review:${item.title_id}:${name}` },
        });
      const season = field(item.season ?? 1, 'season');
      const episode = field('', 'episode');
      const name = h('span', { text: 'Episode' });
      const all = h('input', { type: 'checkbox' });
      all.addEventListener('change', () => {
        name.textContent = all.checked ? 'First episode' : 'Episode';
      });
      return {
        el: h(
          'div',
          { class: 'review-numbers' },
          h('label', {}, h('span', { text: 'Season' }), season),
          h('label', {}, name, episode),
          together.length > 1 &&
            h(
              'label',
              { class: 'review-together' },
              all,
              h('span', { text: `Number all ${together.length} files in this folder in order` }),
            ),
        ),
        episode,
        items: () => (all.checked ? together : [item]),
        /** Null, with the empty field focused, if one is missing. */
        read() {
          const numbers = { season: wholeNumber(season), episode: wholeNumber(episode) };
          const missing = numbers.season === null ? season : numbers.episode === null ? episode : null;
          if (!missing) return numbers;
          toast(`Type the ${missing === season ? 'season' : 'episode'} number first.`, { error: true });
          missing.focus();
          return null;
        },
      };
    }

    function detailOf(item) {
      const [file] = item.files;
      const key = (name) => ({ focusKey: `review:${item.title_id}:${name}` });
      const unnumbered = item.reason === 'unnumbered';
      const unknown = item.reason === 'unknown';
      const beside = items.filter((other) => other.files[0].folder === file.folder);
      const together = beside.filter((other) => other.files.some((f) => f.episode === null));
      const needsNumber = item.files.some((f) => f.episode === null);
      const numbers = numberFields(item, together);

      function answer({ kind, title, year, tmdbId }) {
        let which = [item];
        let place = { season: null, episode: null };
        if (kind === 'show' && needsNumber) {
          place = numbers.read();
          if (!place) return;
          which = numbers.items();
        }
        // The title itself is right, only its match is not.
        const sameTitle = !unnumbered && kind === item.kind && tmdbId !== null;
        run(
          () =>
            sameTitle
              ? api.fixMatch(item.title_id, tmdbId)
              : api.reviewAnswer(fileIds(which), { kind, title, year, tmdbId, ...place }),
          `Saved as ${withYear(title, year)}.`,
        );
      }

      const hide = (which) => {
        const ids = fileIds(which);
        const text = `${count(ids.length, 'file')} hidden. Bring ${ids.length === 1 ? 'it' : 'them'} back at the end of this page.`;
        run(() => api.reviewHide(ids), text);
      };
      const guess = { kind: item.kind, title: item.title, year: item.year, tmdbId: item.tmdb_id };
      const accept = () => run(() => api.reviewAccept([item.title_id]));

      const yes = unnumbered
        ? { label: 'Save', onClick: () => answer(guess) }
        : { label: unknown ? `Keep “${item.title}”` : 'Yes, that’s it', onClick: accept };
      const place = h('div', {}, unnumbered && numbers.el);
      numbers.episode.addEventListener('keydown', (event) => {
        if (event.key !== 'Enter' || !unnumbered) return;
        event.preventDefault();
        answer(guess);
      });
      if (unnumbered) numbers.episode.dataset.first = '';

      const other = h('div', {});
      picker?.destroy();
      picker = titlePicker(item, {
        focusKey: `review:${item.title_id}:search`,
        onChoose: answer,
        onKind: (kind) => {
          if (needsNumber && !unnumbered) other.replaceChildren(...(kind === 'show' ? [numbers.el] : []));
        },
      });

      return [
        h(
          'div',
          { class: 'review-guess' },
          !unknown && artwork(item.poster_path, item.title, { sub: item.year }),
          h(
            'div',
            { class: 'review-text' },
            h('h2', { text: questionFor(item) }),
            h('p', { class: 'review-why', text: reasonFor(item) }),
            h(
              'div',
              { class: 'review-file' },
              icon('folder'),
              h(
                'span',
                {},
                h('b', { text: file.filename }),
                h('small', {
                  text: [file.folder, item.files.length > 1 && `and ${count(item.files.length - 1, 'more file')}`]
                    .filter(Boolean)
                    .join(' · '),
                }),
              ),
            ),
            !unknown && item.overview && h('p', { class: 'review-overview', text: item.overview }),
            place,
            h(
              'div',
              { class: 'review-actions' },
              button(yes.label, {
                icon: 'check',
                variant: unknown ? '' : 'btn-play',
                dataset: { ...key('yes'), ...(unnumbered ? {} : { first: '' }) },
                onClick: yes.onClick,
              }),
              button('Not a movie or show', {
                variant: 'btn-quiet',
                dataset: key('hide'),
                onClick: () => hide([item]),
              }),
              beside.length > 1 &&
                button(`Hide all ${beside.length} in this folder`, {
                  variant: 'btn-quiet',
                  dataset: key('hide-all'),
                  onClick: () => hide(beside),
                }),
            ),
          ),
        ),
        h('h3', { text: unknown ? 'Find it' : 'Something else? Pick the right one' }),
        other,
        picker.el,
      ];
    }

    function hiddenList(files) {
      if (!files.length) return [];
      return [
        h(
          'details',
          { class: 'review-hidden' },
          h('summary', { text: `${count(files.length, 'hidden file')}` }),
          h(
            'ul',
            {},
            files.map((file) =>
              h(
                'li',
                {},
                h('span', {}, h('b', { text: file.filename }), h('small', { text: file.folder })),
                button('Bring back', {
                  variant: 'btn-sm',
                  dataset: { focusKey: `review:back:${file.path}` },
                  onClick: async () => {
                    await attempt(() => api.reviewUnhide([file.path]));
                    await ctx.refresh();
                    refocus();
                  },
                }),
              ),
            ),
          ),
        ),
      ];
    }

    function paintList() {
      const now = JSON.stringify([items, selected?.title_id]);
      if (now === paintedList) return;
      paintedList = now;
      const focusKey = list.contains(document.activeElement) && document.activeElement.dataset.focusKey;
      list.replaceChildren(...items.map(listRow));
      if (focusKey) {
        list.querySelector(`[data-focus-key="${CSS.escape(focusKey)}"]`)?.focus({ preventScroll: true });
      }
      list.querySelector('[aria-current="true"]')?.scrollIntoView({ block: 'nearest' });
    }

    /** Left alone while its file is the same, or typed text would be lost. */
    function paintDetail() {
      const beside = items.filter((i) => i.files[0].folder === selected?.files[0].folder);
      const now = JSON.stringify([selected, beside.map((i) => i.title_id)]);
      if (now === paintedDetail) return;
      paintedDetail = now;
      if (selected) detail.replaceChildren(...detailOf(selected));
    }

    let paintedHidden = null;
    function render(next) {
      markSeen(next.items);
      const open = next.items.reduce((sum, item) => sum + item.files.length, 0);
      head.textContent = [
        next.items.length
          ? `${count(next.items.length, 'title')} to check. The other ${next.total_files - open} videos are ready.`
          : `All ${count(next.total_files, 'video')} are ready.`,
        next.checking && 'Still looking things up…',
      ]
        .filter(Boolean)
        .join(' ');

      const at = Math.max(0, items.indexOf(selected));
      items = next.items;
      selected =
        items.find((item) => item.title_id === selected?.title_id) ??
        items[Math.min(at, items.length - 1)] ??
        null;
      paintList();
      paintDetail();
      done.replaceChildren(
        h('h2', { text: next.checking ? 'Nothing to check so far' : 'All done' }),
        h('p', { text: 'New files that need a look will show up here.' }),
      );
      syncChildren(content, [items.length ? board : done, hidden]);
      const hiddenNow = JSON.stringify(next.hidden);
      if (hiddenNow !== paintedHidden) {
        paintedHidden = hiddenNow;
        const isOpen = hidden.querySelector('details')?.open ?? false;
        hidden.replaceChildren(...hiddenList(next.hidden));
        const box = hidden.querySelector('details');
        if (box) box.open = isOpen;
      }
    }

    const content = h('div', {});
    render(data);
    return {
      el: h(
        'div',
        { class: 'page' },
        h(
          'div',
          { class: 'page-head' },
          h('div', {}, h('h1', { class: 'page-title', text: 'Check files' }), head),
        ),
        content,
      ),
      update: render,
      destroy: () => picker?.destroy(),
    };
  },
};
