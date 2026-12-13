import { defineCollection } from 'astro:content';
import { glob } from 'astro/loaders';
import { z } from 'astro/zod';
import { pages } from './nav.mjs';

const docs = defineCollection({
  loader: glob({ pattern: '**/*.md', base: './src/content/docs' }),
  schema: z.object({
    title: z.string(),
    description: z.string(),
  }),
});

// Markdown files that live elsewhere in the repository, such as the changelog.
const repo = defineCollection({
  loader: glob({
    pattern: pages.flatMap((page) => (page.file ? [page.file] : [])),
    base: '..',
    generateId: ({ entry }) => entry,
  }),
});

export const collections = { docs, repo };
