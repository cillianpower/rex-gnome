// Markdown plugins for the site, in the visitor form of Astro's Markdown
// processor.
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import Slugger from 'github-slugger';
import { base, href, pages, repo } from '../nav.mjs';

const repoRoot = fileURLToPath(new URL('../../../', import.meta.url));

function element(tagName, properties, children = []) {
  return { type: 'element', tagName, properties, children };
}

function icon(className, paths) {
  return element(
    'svg',
    {
      className: [className],
      viewBox: '0 0 16 16',
      fill: 'none',
      stroke: 'currentColor',
      strokeWidth: '1.25',
      strokeLinecap: 'round',
      strokeLinejoin: 'round',
      ariaHidden: 'true',
    },
    paths.map((d) => element('path', { d })),
  );
}

const linkIcon = ['M6.9 9.1a2.6 2.6 0 0 0 3.7 0l2.2-2.2a2.6 2.6 0 0 0-3.7-3.7l-.6.6', 'M9.1 6.9a2.6 2.6 0 0 0-3.7 0L3.2 9.1a2.6 2.6 0 0 0 3.7 3.7l.6-.6'];
const copyIcon = ['M6.5 5.5h5.25c.7 0 1.25.55 1.25 1.25V12c0 .7-.55 1.25-1.25 1.25H6.5c-.7 0-1.25-.55-1.25-1.25V6.75c0-.7.55-1.25 1.25-1.25Z', 'M10.75 5.5V4c0-.7-.55-1.25-1.25-1.25H4.25C3.55 2.75 3 3.3 3 4v5.25c0 .7.55 1.25 1.25 1.25h1'];
const doneIcon = ['m3.5 8.5 3 3 6-7'];

/** Where a link in a Markdown file leads on the site. */
function resolveLink(target, fileURL) {
  if (/^([a-z][a-z0-9+.-]*:|#|\/\/)/i.test(target)) return target;
  if (target.startsWith('/')) return base + target;

  // A relative link names a file in the repository. It leads to that file's
  // page here, or to the file on GitHub when it has no page.
  if (!fileURL) return target;
  const [file, hash = ''] = target.split('#');
  const from = path.dirname(fileURLToPath(fileURL));
  const inRepo = path.relative(repoRoot, path.resolve(from, file));
  if (inRepo.startsWith('..')) return target;
  const page = pages.find((candidate) => candidate.file === inRepo);
  const suffix = hash ? `#${hash}` : '';
  return page ? href(page.slug) + suffix : `${repo}/blob/main/${inRepo}${suffix}`;
}

/** The layout shows the title, so the page's own first heading goes. */
export const stripTitle = {
  name: 'strip-title',
  heading(node, ctx) {
    if (node.depth === 1) ctx.removeNode(node);
  },
};

export function docsHast() {
  const slugger = new Slugger();
  return {
    name: 'rex-gnome-docs',
    element: [
      {
        filter: ['a'],
        visit(node, ctx) {
          const target = node.properties?.href;
          if (typeof target !== 'string') return;
          const resolved = resolveLink(target, ctx.fileURL);
          if (resolved !== target) ctx.setProperty(node, 'href', resolved);
        },
      },
      {
        filter: ['h2', 'h3'],
        visit(node, ctx) {
          const id = slugger.slug(ctx.textContent(node));
          ctx.setProperty(node, 'id', id);
          ctx.appendChild(
            node,
            element('a', { className: ['heading-link'], href: `#${id}`, ariaLabel: 'Link to this section' }, [
              icon('icon', linkIcon),
            ]),
          );
        },
      },
      {
        filter: ['pre'],
        visit(node, ctx) {
          ctx.wrapNode(
            node,
            element('div', { className: ['code-block'] }, [
              element('button', { type: 'button', className: ['copy-code'], ariaLabel: 'Copy code' }, [
                icon('copy-idle', copyIcon),
                icon('copy-done', doneIcon),
              ]),
            ]),
          );
        },
      },
      {
        filter: ['table'],
        visit(node, ctx) {
          ctx.wrapNode(node, element('div', { className: ['table-panel'] }));
        },
      },
    ],
  };
}
