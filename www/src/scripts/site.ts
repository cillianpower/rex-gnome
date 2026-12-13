// The behavior of the page: the menu on small screens, search, the copy
// buttons, and the mark on the current section in the sidebar.

const base = document.body.dataset.base ?? '';

// Menu

const menu = document.querySelector<HTMLElement>('.menu');
const toggle = document.querySelector<HTMLButtonElement>('.menu-toggle');

function setMenu(open: boolean) {
  if (!menu || !toggle) return;
  menu.classList.toggle('open', open);
  menu.inert = !open;
  toggle.classList.toggle('open', open);
  toggle.setAttribute('aria-expanded', String(open));
  toggle.setAttribute('aria-label', open ? 'Close menu' : 'Open menu');
}

toggle?.addEventListener('click', () => setMenu(!menu?.classList.contains('open')));
menu?.addEventListener('click', (event) => {
  if ((event.target as Element).closest('a')) setMenu(false);
});

// The button casts a shadow when the page has scrolled under it.
function liftToggle() {
  toggle?.classList.toggle('lifted', window.scrollY > 8 && !menu?.classList.contains('open'));
}
window.addEventListener('scroll', liftToggle, { passive: true });
toggle?.addEventListener('click', liftToggle);

// Search

interface Hit {
  url: string;
  excerpt: string;
  meta: { title?: string };
  sub_results: { title: string; url: string; excerpt: string }[];
}

interface Pagefind {
  init(): Promise<void>;
  debouncedSearch(query: string, options?: object, wait?: number): Promise<{ results: { data(): Promise<Hit> }[] } | null>;
}

const dialog = document.querySelector<HTMLDialogElement>('.search')!;
const input = dialog.querySelector<HTMLInputElement>('input')!;
const results = dialog.querySelector<HTMLElement>('.search-results')!;
let pagefind: Pagefind | undefined;
let selected = -1;

async function loadPagefind() {
  if (pagefind) return pagefind;
  // The index exists only in a built site, so the import must stay out of the bundle.
  const url = `${base}/pagefind/pagefind.js`;
  const loaded: Pagefind = await import(/* @vite-ignore */ url);
  await loaded.init();
  pagefind = loaded;
  return loaded;
}

function note(text: string) {
  const node = document.createElement('p');
  node.className = 'search-note';
  node.textContent = text;
  results.replaceChildren(node);
  selected = -1;
}

function items() {
  return [...results.querySelectorAll<HTMLAnchorElement>('.search-item')];
}

function select(index: number) {
  const list = items();
  if (list.length === 0) return;
  selected = (index + list.length) % list.length;
  list.forEach((item, i) => item.setAttribute('aria-selected', String(i === selected)));
  list[selected].scrollIntoView({ block: 'nearest' });
}

// Pagefind returns excerpts as HTML that it escaped, with <mark> around each match.
function item(url: string, title: string, excerpt: string, sub: boolean) {
  const link = document.createElement('a');
  link.className = sub ? 'search-item sub' : 'search-item';
  link.href = url;
  link.setAttribute('role', 'option');
  const heading = document.createElement('span');
  heading.className = 'search-title';
  heading.textContent = title;
  const text = document.createElement('span');
  text.innerHTML = excerpt;
  link.append(heading, text);
  return link;
}

async function search() {
  const query = input.value.trim();
  if (!query) {
    results.replaceChildren();
    selected = -1;
    return;
  }
  let engine: Pagefind;
  try {
    engine = await loadPagefind();
  } catch {
    note('Search works in the built site. Run npm run build, then npm run preview.');
    return;
  }
  const found = await engine.debouncedSearch(query, {}, 120);
  // A null result means that a newer search replaced this one.
  if (!found) return;
  const hits = await Promise.all(found.results.slice(0, 6).map((result) => result.data()));
  if (hits.length === 0) {
    note('No results.');
    return;
  }
  const nodes: HTMLElement[] = [];
  for (const hit of hits) {
    const title = hit.meta.title ?? hit.url;
    nodes.push(item(hit.url, title, hit.excerpt, false));
    for (const part of hit.sub_results.filter((sub) => sub.url !== hit.url).slice(0, 3)) {
      nodes.push(item(part.url, part.title, part.excerpt, true));
    }
  }
  results.replaceChildren(...nodes);
  select(0);
}

function openSearch() {
  setMenu(false);
  if (!dialog.open) dialog.showModal();
  input.select();
  input.setAttribute('aria-expanded', 'true');
  // Start the download of the index before the first key.
  loadPagefind().catch(() => {});
}

for (const button of document.querySelectorAll('[data-search-open]')) {
  button.addEventListener('click', openSearch);
}
dialog.querySelector('.search-close')?.addEventListener('click', () => dialog.close());
dialog.addEventListener('close', () => input.setAttribute('aria-expanded', 'false'));
dialog.addEventListener('click', (event) => {
  if (event.target === dialog) dialog.close();
});
input.addEventListener('input', search);
input.addEventListener('keydown', (event) => {
  if (event.key === 'ArrowDown') {
    event.preventDefault();
    select(selected + 1);
  } else if (event.key === 'ArrowUp') {
    event.preventDefault();
    select(selected - 1);
  } else if (event.key === 'Enter') {
    items()[selected]?.click();
  }
});
results.addEventListener('click', (event) => {
  if ((event.target as Element).closest('a')) dialog.close();
});

const mac = /Mac|iPhone|iPad/.test(navigator.platform);
for (const key of document.querySelectorAll('[data-search-key]')) {
  key.textContent = mac ? '⌘K' : 'Ctrl K';
}

document.addEventListener('keydown', (event) => {
  const typing = (event.target as Element).closest?.('input, textarea, [contenteditable]');
  const shortcut = event.key.toLowerCase() === 'k' && (mac ? event.metaKey : event.ctrlKey);
  if (shortcut || (event.key === '/' && !typing)) {
    event.preventDefault();
    openSearch();
  } else if (event.key === 'Escape') {
    setMenu(false);
  }
});

// Copy buttons

document.addEventListener('click', async (event) => {
  const button = (event.target as Element).closest<HTMLButtonElement>('.copy-code');
  const code = button?.parentElement?.querySelector('pre');
  if (!button || !code) return;
  await navigator.clipboard.writeText(code.innerText.replace(/\n$/, ''));
  button.dataset.copied = '';
  setTimeout(() => delete button.dataset.copied, 1500);
});

// The current section

const sectionLinks = new Map<string, HTMLAnchorElement[]>();
for (const link of document.querySelectorAll<HTMLAnchorElement>('.toc a')) {
  const id = decodeURIComponent(link.hash.slice(1));
  sectionLinks.set(id, [...(sectionLinks.get(id) ?? []), link]);
}

function markSection() {
  let current: string | undefined;
  for (const id of sectionLinks.keys()) {
    const heading = document.getElementById(id);
    if (heading && heading.getBoundingClientRect().top <= 96) current = id;
  }
  for (const [id, links] of sectionLinks) {
    for (const link of links) {
      if (id === current) link.setAttribute('aria-current', 'location');
      else link.removeAttribute('aria-current');
    }
  }
}

if (sectionLinks.size > 0) {
  window.addEventListener('scroll', markSection, { passive: true });
  markSection();
}
