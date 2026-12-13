import { defineConfig } from 'astro/config';
import { satteri } from '@astrojs/markdown-satteri';
import { docsHast, stripTitle } from './src/plugins/markdown.mjs';
import { base, site } from './src/nav.mjs';

export default defineConfig({
  site,
  base,
  trailingSlash: 'always',
  markdown: {
    // The colors come from CSS variables, so one build serves light and dark.
    shikiConfig: { theme: 'css-variables' },
    processor: satteri({
      mdastPlugins: [stripTitle],
      hastPlugins: [docsHast],
    }),
  },
  vite: {
    // Pages render Markdown, the icon, and the screenshot from the repository root.
    server: { fs: { allow: ['..'] } },
  },
});
