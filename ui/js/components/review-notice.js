// The small "3 titles need a look" note. It appears once for each new find.

import { api } from '../api.js';
import { button, h, icon } from '../dom.js';
import { pref, setPref } from '../prefs.js';
import { state } from '../state.js';

const RETRY_MS = 15000;

const keyOf = (item) => `${item.files[0].file_id}:${item.reason}`;

let notice = null;
let timer = null;

function close() {
  notice?.remove();
  notice = null;
}

/** Forgets everything that is no longer in the list, so it cannot grow. */
export function markSeen(items) {
  setPref('reviewSeen', items.map(keyOf));
  close();
}

/** Asks what needs a look, now that nothing is being looked up any more. */
export async function checkReview({ isBusy, open }) {
  clearTimeout(timer);
  if (!state.settings.onboarded) return;
  // Never over a video, a dialog or the screen itself.
  if (isBusy()) {
    timer = setTimeout(() => checkReview({ isBusy, open }), RETRY_MS);
    return;
  }
  const { items, checking } = await api.listReview();
  if (checking) return;
  const seen = new Set(pref('reviewSeen'));
  if (!items.some((item) => !seen.has(keyOf(item)))) {
    if (!items.length) close();
    return;
  }
  close();
  const text = items.length === 1 ? '1 title needs a look' : `${items.length} titles need a look`;
  notice = h(
    'div',
    { class: 'notice', role: 'status' },
    icon('info'),
    h('span', { text }),
    button('Look', {
      variant: 'btn-play btn-sm',
      onClick: () => {
        markSeen(items);
        open();
      },
    }),
    button('Not now', { variant: 'btn-quiet btn-sm', onClick: () => markSeen(items) }),
  );
  document.body.append(notice);
}
