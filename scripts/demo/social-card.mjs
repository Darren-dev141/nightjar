// Render the Nightjar homepage as a 1200 × 630 link preview, entirely from local assets.
// node scripts/demo/social-card.mjs [output.png]
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT_MODULE || 'playwright-core');
const homepage = new URL('../../site/index.html', import.meta.url);
const output = process.argv[2] || fileURLToPath(new URL('assets/og.png', homepage));
const browser = await chromium.launch({
  ...(process.env.CHROMIUM_EXECUTABLE ? { executablePath: process.env.CHROMIUM_EXECUTABLE }
    : process.env.PLAYWRIGHT_BROWSERS_PATH ? {} : { channel: 'chrome' }),
  args: ['--force-color-profile=srgb'],
});
try {
  const page = await browser.newPage({
    viewport: { width: 1200, height: 630 },
    offline: true,
    colorScheme: 'dark',
    reducedMotion: 'reduce',
  });
  const errors = [];
  page.on('requestfailed', request => errors.push(request.url()));
  await page.goto(homepage.href);

  // The card keeps the wordmark, the headline and the app, which runs over the bottom edge below its Resume button.
  await page.addStyleTag({ content: `
    html { overflow: hidden; }
    .main-nav, .language, .lead, .actions, figcaption, main > :not(.overview), .site-footer { display: none !important; }
    .wrap { width: 1080px; }
    .site-header .wrap { min-height: 0; padding-top: 52px; }
    .site-header .brand { min-height: 0; margin: 0; padding: 0; gap: 14px; font-size: 36px; }
    .site-header .brand img { width: 48px; height: 48px; }
    .introduction { padding-block: 24px 38px; }
    .introduction h1 { font-size: 84px; white-space: nowrap; }
  ` });
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all([...document.querySelectorAll('.site-header img, .overview img')].map(img => img.decode()));
    for (const selector of ['.brand', 'h1']) {
      const box = document.querySelector(selector).getBoundingClientRect();
      if (!box.width || box.left < 0 || box.top < 0 || box.right > innerWidth || box.bottom > innerHeight) {
        throw new Error('Social card layout does not fit: ' + selector);
      }
    }
    const app = document.querySelector('.overview img').getBoundingClientRect();
    if (app.left < 0 || app.right > innerWidth || innerHeight - app.top < app.width * .33) throw new Error('Social card shows too little of the app');
  });
  if (errors.length) throw new Error('Missing local assets: ' + errors.join(', '));
  await page.screenshot({ path: output, type: 'png' });
  console.log(output);
} finally {
  await browser.close();
}
