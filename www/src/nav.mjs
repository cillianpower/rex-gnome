// The one list of pages. It gives the sidebar its order, each page its
// address, and Markdown links their targets.
//
// `doc` names a page in src/content/docs. `file` names a Markdown file
// elsewhere in the repository, which the site shows without a copy.

export const site = 'https://grikomsn.github.io';
export const base = '/rex-gnome';
export const repo = 'https://github.com/grikomsn/rex-gnome';

export const nav = [
  {
    items: [
      { slug: '', doc: 'index' },
      { slug: 'installation', doc: 'installation' },
    ],
  },
  {
    title: 'Use',
    items: [
      { slug: 'hosts', doc: 'hosts' },
      { slug: 'settings-and-themes', doc: 'settings-and-themes' },
      { slug: 'keyboard-shortcuts', doc: 'keyboard-shortcuts' },
      { slug: 'scripting', doc: 'scripting' },
    ],
  },
  {
    title: 'Reference',
    items: [
      { slug: 'features', doc: 'features' },
      {
        slug: 'mac-parity',
        file: 'docs/mac-parity.md',
        title: 'Compared with Rex for Mac',
        description: 'How the layout, behavior, and colors of rex-gnome compare with Rex for Mac.',
      },
      {
        slug: 'protocol',
        file: 'docs/protocol.md',
        title: 'Protocol Notes',
        description: 'How rex-gnome uses the Rex server API, with details that the server documentation does not give.',
      },
      {
        slug: 'changelog',
        file: 'CHANGELOG.md',
        title: 'Changelog',
        description: 'What changed in each release of rex-gnome.',
      },
    ],
  },
  {
    title: 'Develop',
    items: [
      { slug: 'build-from-source', doc: 'build-from-source' },
      {
        slug: 'contributing',
        file: 'CONTRIBUTING.md',
        title: 'Contributing',
        description: 'How to send a change to rex-gnome, and how to make a release.',
      },
    ],
  },
];

export const pages = nav.flatMap((group) =>
  group.items.map((item) => ({ ...item, section: group.title })),
);

/** The address of a page, for a slug such as `installation`. */
export function href(slug) {
  return slug ? `${base}/${slug}/` : `${base}/`;
}
