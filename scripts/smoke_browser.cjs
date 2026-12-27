// Optional browser regression gate. Run after cargo build --locked; see README.
const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const { once } = require("node:events");
const http = require("node:http");
const { readFile } = require("node:fs/promises");
const { setTimeout: delay } = require("node:timers/promises");
const { test } = require("node:test");
const { chromium } = require("playwright-core");

async function listen(server) {
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return "http://127.0.0.1:" + server.address().port;
}

test("generate, copy, download and embed a public avatar", { timeout: 45000 }, async t => {
  // Keep the telemetry collector and the embedding page on another local origin.
  const local = http.createServer((request, response) => {
    request.resume();
    if (request.url === "/embed") {
      response.setHeader("Content-Type", "text/html");
      response.setHeader("Cross-Origin-Embedder-Policy", "require-corp");
      response.end('<!doctype html><img alt="avatar">');
    } else {
      response.end();
    }
  });
  const endpoint = await listen(local);

  const reservation = http.createServer();
  const base = await listen(reservation);
  await new Promise(resolve => reservation.close(resolve));
  const service = spawn(process.argv[2] || "target/debug/hashavatar-website", [], {
    stdio: "inherit",
    env: {
      PUBLIC_WEBSITE_HOST: "127.0.0.1",
      PORT: new URL(base).port,
      HASHAVATAR_OTLP: "enabled",
      HASHAVATAR_OTLP_ENDPOINT: endpoint + "/v1/metrics",
    },
  });
  t.after(async () => {
    if (service.exitCode === null) {
      const exited = once(service, "exit");
      service.kill();
      await exited;
    }
    local.close();
  });
  const browser = await chromium.launch({ channel: "chrome" });
  t.after(() => browser.close());
  const page = await browser.newPage({ viewport: { width: 1366, height: 960 } });
  page.setDefaultTimeout(5000);
  const errors = [];
  const images = [];
  // Chromium omits Beacon blob bodies from its network events.
  await page.addInitScript(() => {
    const send = navigator.sendBeacon.bind(navigator);
    window.eventsSent = [];
    navigator.sendBeacon = (endpoint, body) => {
      window.eventsSent.push(body.text().then(JSON.parse));
      return send(endpoint, body);
    };
  });
  page.on("pageerror", error => errors.push(error.message));
  page.on("console", msg => {
    if (msg.type() === "error") errors.push(msg.text());
  });
  page.on("request", req => {
    const path = new URL(req.url()).pathname;
    if (path === "/v1/avatar.webp") images.push(req.url());
  });
  for (let i = 0; i < 50; i++) {
    if (await fetch(base + "/healthz").then(r => r.ok, () => false)) break;
    await delay(100);
  }
  await page.goto(base, { waitUntil: "networkidle" });
  const current = async () => new URL(await page.textContent("#avatar-url"));
  const preview = page.locator("#avatar-preview");
  const dog = page.locator('.example-card[value="dog"]');
  assert.equal(await preview.getAttribute("src"), (await current()).pathname + (await current()).search);
  assert.equal(images.filter(url => new URL(url).searchParams.get("size") === "256").length, 1);
  assert.equal(images.some(url => new URL(url).searchParams.has("ts")), false);
  assert.equal((await current()).pathname, "/v1/avatar.webp");
  const initial = await current();
  assert.equal(await page.inputValue("#style-version"), "");
  assert.equal(await page.getAttribute("#style-version", "placeholder"), "Default");
  assert.equal(initial.searchParams.has("style_version"), false);
  assert.equal(await page.locator("#copy-signed-button").count(), 0);
  assert.deepEqual(await page.evaluate(() => Promise.all(window.eventsSent)), []);

  await page.fill("#style-version", "v2");
  assert.equal((await current()).searchParams.get("style_version"), "v2");
  await page.fill("#style-version", "");
  assert.equal((await current()).href, initial.href);
  assert.equal(await page.locator("#download-button").evaluate(el => el.href), initial.href);

  images.length = 0;
  await page.selectOption("#size", "512");
  await page.waitForLoadState("networkidle");
  assert.equal(images.length, 1);
  await page.fill("#identity", "Demo42 + 東京");
  await page.fill("#tenant", "example_org");
  await page.fill("#style-version", "sample-v1");
  await page.selectOption("#accessory", "hat");
  await page.selectOption("#expression", "happy");
  await page.fill("#identity", "User43 + 東京");
  await page.waitForFunction(() => document.querySelectorAll(".example-card img").length === 12 &&
    [...document.querySelectorAll(".example-card img")].every(img =>
      img.naturalWidth && new URL(img.src).searchParams.get("id") === "User43 + 東京"));
  const preset = new URL(await dog.locator("img").getAttribute("src"), base);
  preset.searchParams.set("size", "512");
  await dog.click();
  const direct = await current();
  assert.equal(direct.href, preset.href);
  assert.equal(direct.searchParams.get("tenant"), "example_org");
  assert.equal(direct.searchParams.get("style_version"), "sample-v1");
  assert.equal(direct.searchParams.get("accessory"), "hat");
  assert.equal(direct.searchParams.get("expression"), "happy");
  assert.equal(await dog.getAttribute("aria-pressed"), "true");
  assert.equal(await dog.evaluate(el => el === document.activeElement), true);
  assert.equal(await preview.getAttribute("src"), direct.pathname + direct.search);
  assert.equal(await page.locator("#download-button").evaluate(el => el.href), direct.href);
  assert.equal(await page.locator("#open-button").evaluate(el => el.href), direct.href);
  await page.click("#copy-button");
  await page.waitForFunction(() => document.querySelector("#copy-status").textContent === "Copied");
  const downloaded = page.waitForEvent("download");
  await page.click("#download-button");
  const file = await downloaded;
  assert.equal(file.suggestedFilename(), "hashavatar-dog.webp");
  const response = await fetch(direct);
  assert.equal(response.headers.get("content-type"), "image/webp");
  assert.deepEqual(await readFile(await file.path()), Buffer.from(await response.arrayBuffer()));

  const opened = page.context().waitForEvent("page");
  await page.click("#open-button");
  const raw = await opened;
  await raw.waitForLoadState("load");
  assert.equal(raw.url(), direct.href);
  assert.equal(await raw.locator("img").evaluate(img => img.naturalWidth), 512);
  await raw.close();

  const embedded = await browser.newPage();
  await embedded.goto(endpoint + "/embed");
  assert.equal(await embedded.locator("img").evaluate(async (img, url) => {
    img.src = url;
    await img.decode();
    return img.naturalWidth;
  }, direct.href), 512);
  await embedded.close();

  await page.selectOption("#kind", "planet");
  assert.equal(await page.isDisabled("#accessory"), true);
  assert.equal((await current()).searchParams.get("accessory"), "none");
  await page.selectOption("#kind", "dog");
  assert.equal((await current()).href, direct.href);

  await page.fill("#identity", "界".repeat(171));
  assert.equal(await page.isDisabled("#copy-button"), true);
  assert.equal(await page.getAttribute("#download-button", "href"), null);
  await page.fill("#identity", "User43");
  await page.fill("#tenant", "two words");
  assert.equal(await page.isVisible("#tenant-error"), true);
  await page.fill("#tenant", "valid");
  assert.equal(await page.isDisabled("#copy-button"), false);
  const events = await page.evaluate(() => Promise.all(window.eventsSent));
  assert(events.some(event => event.kind === "dog" && event.size === 512));
  for (const event of events) {
    for (const field of ["id", "identity", "tenant", "style_version", "url"]) {
      assert(!Object.hasOwn(event, field));
    }
  }

  const phone = await browser.newPage({ viewport: { width: 390, height: 844 } });
  phone.setDefaultTimeout(5000);
  const requests = [];
  phone.on("request", req => {
    if (req.url().startsWith(base + "/v1/avatar")) requests.push(req.url());
  });
  await phone.goto(base, { waitUntil: "networkidle" });
  assert.equal(requests.length, 1, "defer offscreen gallery");
  // Verify cache reuse at the origin, not just the presence of cache headers.
  const counts = await phone.evaluate(async () => {
    const renders = async () => (await (await fetch("/metrics")).json()).avatar_rendered_total;
    const initial = await renders();
    const deltas = [];
    for (const size of [180, 180, 240, 180]) {
      const img = new Image();
      img.src = "/v1/avatar.webp?id=cache-check&size=" + size;
      await img.decode();
      deltas.push([img.naturalWidth, (await renders()) - initial]);
    }
    return deltas;
  });
  assert.deepEqual(counts, [[180, 1], [180, 1], [240, 2], [180, 2]]);
  requests.length = 0;
  await phone.fill("#identity", "界".repeat(171));
  await delay(500);
  assert.equal(requests.length, 0, "invalid IDs should not be requested");
  await phone.fill("#identity", "phone-example");
  await phone.waitForFunction(() => {
    const img = document.querySelector("#avatar-preview");
    return img.complete && img.naturalWidth && img.src.includes("phone-example");
  });
  assert.equal(requests.length, 1);
  await phone.locator("#example-grid").scrollIntoViewIfNeeded();
  await phone.waitForFunction(() => [...document.querySelectorAll(".example-card img")].every(
    img => img.naturalWidth && img.src.includes("phone-example")));
  assert.equal(requests.length, 13);
  await phone.close();

  await page.bringToFront();
  for (const path of ["/", "/ar/", "/de/docs"]) {
    await page.setViewportSize({ width: 375, height: 812 });
    await page.goto(base + path);
    if (!path.endsWith("docs")) {
      assert((await preview.boundingBox()).y < 600);
    }
    await page.locator(".language-switcher summary").click();
    const menu = await page.locator(".language-menu").boundingBox();
    assert(menu.x >= 0 && menu.x + menu.width <= 375);
    await page.fill(".language-search", "francais");
    assert.equal(await page.locator(".language-list a:visible").count(), 3);
    await page.fill(".language-search", "de-DE");
    assert.equal(await page.locator(".language-list a:visible").count(), 1);
    await page.keyboard.press("ArrowDown");
    assert.equal(await page.locator(".language-list a:focus").getAttribute("lang"), "de-DE");
    // Chromium can deliver the opening toggle after the first keypress.
    await page.locator(".language-switcher").dispatchEvent("toggle");
    assert.equal(await page.evaluate(() => document.activeElement.lang), "de-DE");
    await page.keyboard.press("Escape");
    assert.equal(await page.locator(".language-menu").isVisible(), false);
    assert.equal(await page.locator(".language-switcher summary:focus").count(), 1);
  }
  assert.deepEqual(errors, []);
});
