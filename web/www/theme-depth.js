// The Depth theme's motion (theme-depth.css): moving between pages, the page you leave steps back and the next one
// comes forward, following the finger. Scale only: opacity on a page would fade the glass cards inside it as well.
// main.js turns it on and off with the theme.

let pager = null;
let raf = 0, idle = 0, moving = false;
const reduce = window.matchMedia ? window.matchMedia('(prefers-reduced-motion: reduce)') : null;

function grids() {
  const out = [];
  for (const page of pager.children) {
    if (!page.classList.contains('page')) continue;
    const grid = page.querySelector(':scope > .grid');
    if (grid) out.push([page, grid]);
  }
  return out;
}

function frame() {
  raf = 0;
  if (!pager) return;
  const w = pager.clientWidth || 1, x = pager.scrollLeft;
  const still = (reduce && reduce.matches) || document.body.classList.contains('e-ink');
  for (const [page, grid] of grids()) {
    // 0 for the page on screen, 1 for a page a whole screen away; eased, so the step back is quick at first. Only a
    // page partly in view is scaled, so one out of sight (a new page whose widgets measure themselves, say) always
    // has its real size. A page stays scaled while the finger rests mid-swipe; once the pager snaps, none is in part.
    const a = Math.min(1, Math.abs((page.offsetLeft - x) / w));
    const t = still || a < 0.002 || a > 0.998 ? '' : `scale(${(1 - 0.065 * a * (2 - a)).toFixed(4)})`;
    if (grid.style.transform !== t) grid.style.transform = t;
    const hint = moving && a < 1 ? 'transform' : '';
    if (grid.style.willChange !== hint) grid.style.willChange = hint;
  }
}

function update() {
  if (!raf) raf = requestAnimationFrame(frame);
}

// a swipe: the pages follow the finger, on layers of their own while they move
function onScroll() {
  moving = true;
  clearTimeout(idle);
  // the will-change hints go once the pages are still, so the cards are not kept on layers of their own
  idle = setTimeout(() => { moving = false; update(); }, 180);
  update();
}

// pages rebuilt with a new layout, a resize or the theme turned on are not a swipe: the pages are only measured again
const observer = window.MutationObserver ? new MutationObserver(update) : null;

export function depthMotion(on) {
  if (on === (pager !== null)) return;
  if (on) {
    pager = document.getElementById('pager');
    if (!pager) return;
    pager.addEventListener('scroll', onScroll, { passive: true });
    window.addEventListener('resize', update);
    if (observer) observer.observe(pager, { childList: true });
    update();
    return;
  }
  pager.removeEventListener('scroll', onScroll);
  window.removeEventListener('resize', update);
  if (observer) observer.disconnect();
  clearTimeout(idle);
  if (raf) cancelAnimationFrame(raf);
  raf = 0;
  moving = false;
  for (const [, grid] of grids()) { grid.style.transform = ''; grid.style.willChange = ''; }
  pager = null;
}
