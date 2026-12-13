// The title and the description of each page in src/nav.mjs.
import { getEntry } from 'astro:content';
import { pages } from './nav.mjs';

export interface PageMeta {
  slug: string;
  title: string;
  description: string;
  section?: string;
}

export async function pageMeta(): Promise<PageMeta[]> {
  return Promise.all(
    pages.map(async (page) => {
      const entry = page.doc ? await getEntry('docs', page.doc) : undefined;
      if (page.doc && !entry) throw new Error(`No Markdown file for the page "${page.slug}". Check src/nav.mjs.`);
      return {
        slug: page.slug,
        title: page.title ?? entry!.data.title,
        description: page.description ?? entry!.data.description,
        section: page.section,
      };
    }),
  );
}
