// Draws the picture that a link to a page shows on other sites: the icon,
// the title, and the description, in the look of the site. It also draws the
// app icon as a PNG.
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { Renderer } from '@takumi-rs/core';
import { fromHtml } from '@takumi-rs/helpers/html';

// The build runs in www/. These paths can't use import.meta.url, because the
// bundler moves this code.
const fontFile = path.resolve('node_modules/@fontsource-variable/inter/files/inter-latin-wght-normal.woff2');
const iconFile = path.resolve('../crates/rex-gnome/data/icons/hicolor/scalable/apps/io.github.grikomsn.RexGnome.svg');

export const width = 1200;
export const height = 630;

const ink = '#181d16';
const paper = '#f5f5f4';
const soft = 'rgba(24, 29, 22, 0.62)';
const muted = '#a5a5a3';

const renderer = new Renderer();

let assets;
function loadAssets() {
  assets ??= Promise.all([readFile(fontFile), readFile(iconFile)]).then(([font, icon]) => ({
    fonts: [{ name: 'Inter', data: font }],
    icon: `data:image/svg+xml;base64,${icon.toString('base64')}`,
  }));
  return assets;
}

function escape(text) {
  return text.replace(/[&<>"]/g, (character) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[character]);
}

async function render(html, size, withFonts) {
  const { fonts } = await loadAssets();
  const { node, css } = fromHtml(html);
  return renderer.render(node, { ...size, css, fonts: withFonts ? fonts : [] });
}

/** A PNG of 1200 by 630 for one page. */
export async function renderOg({ title, section, description }) {
  const { icon } = await loadAssets();
  const prefix = section
    ? `<span style="margin-right: 22px; color: ${muted}">${escape(section)}</span>
       <svg width="44" height="44" viewBox="0 0 16 16" style="margin: 8px 14px 0 0">
         <path d="m6 3 5 5-5 5" fill="none" stroke="${muted}" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" />
       </svg>`
    : '';
  // The picture of the icon has empty space around its tile, so it is drawn larger and pulled back.
  const html = `
    <div style="display: flex; flex-direction: column; justify-content: space-between; width: 100%; height: 100%; padding: 72px 80px 76px; background-color: ${paper}; color: ${ink}; font-family: Inter">
      <div style="display: flex; align-items: center; font-size: 34px; letter-spacing: -0.015em">
        <img src="${icon}" width="132" height="132" style="margin: -14px 14px -14px -14px" />
        <span>rex-gnome</span>
        <span style="margin-left: 12px; color: ${muted}">Docs</span>
      </div>
      <div style="display: flex; flex-direction: column">
        <div style="display: flex; flex-wrap: wrap; align-items: center; font-size: 76px; line-height: 1.12; letter-spacing: -0.025em">
          ${prefix}
          <span>${escape(title)}</span>
        </div>
        <div style="max-width: 940px; margin-top: 26px; color: ${soft}; font-size: 33px; line-height: 1.42; letter-spacing: -0.005em">${escape(description)}</div>
      </div>
    </div>`;
  return render(html, { width, height }, true);
}

/** The app icon as a PNG, on the color of the page when `background` is true. */
export async function renderIcon(size, background) {
  const { icon } = await loadAssets();
  if (!background) return render(`<img src="${icon}" style="width: 100%; height: 100%" />`, { width: size, height: size }, false);
  // A little larger than the frame, so that less of it is empty space.
  const drawn = Math.round(size * 1.08);
  const html = `
    <div style="display: flex; align-items: center; justify-content: center; width: 100%; height: 100%; background-color: ${paper}">
      <img src="${icon}" width="${drawn}" height="${drawn}" style="flex-shrink: 0" />
    </div>`;
  return render(html, { width: size, height: size }, false);
}
