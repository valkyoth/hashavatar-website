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

async function startService(t, collector) {
  const endpoint = collector && await listen(collector);
  const reservation = http.createServer();
  const base = await listen(reservation);
  await new Promise(resolve => reservation.close(resolve));
  const env = {
    PUBLIC_WEBSITE_HOST: "127.0.0.1",
    PORT: new URL(base).port,
    HASHAVATAR_OTLP: endpoint ? "enabled" : "disabled",
  };
  if (endpoint) env.HASHAVATAR_OTLP_ENDPOINT = endpoint + "/v1/metrics";
  const service = spawn(process.argv[2] || "target/debug/hashavatar-website", [], {
    stdio: "inherit", env,
  });
  t.after(async () => {
    if (service.pid && service.exitCode === null && service.signalCode === null) {
      const exited = once(service, "exit");
      service.kill();
      await exited;
    }
    // Keep the collector alive for the final export during graceful shutdown.
    collector?.close();
  });
  await once(service, "spawn");
  for (let i = 0; i < 50; i++) {
    if (service.exitCode !== null || service.signalCode !== null) {
      throw new Error("Website exited before becoming ready: " + (service.exitCode ?? service.signalCode));
    }
    if (await fetch(base + "/healthz", { method: "HEAD" }).then(r => r.ok, () => false)) {
      return { base, endpoint };
    }
    await delay(100);
  }
  throw new Error("Website did not become ready at " + base);
}

test("browser cache reuses canonical avatars across equivalent URLs", { timeout: 15000 }, async t => {
  // The render counter is process-wide. Only this page may render on this service.
  const { base } = await startService(t);
  const browser = await chromium.launch({ channel: "chrome" });
  t.after(() => browser.close());
  const page = await browser.newPage();
  await page.goto(base + "/docs");

  const renders = async () => {
    const response = await fetch(base + "/metrics");
    assert.equal(response.status, 200);
    return (await response.json()).avatar_rendered_total;
  };
  assert.equal(await renders(), 0, "fresh service should have no avatar renders");
  for (const [path, size, expectedRenders] of [
    ["/v1/avatar.webp?id=cache-check&size=180", 180, 1],
    ["/v1/avatar.webp?size=180&kind=CAT&id=%20cache-check%20", 180, 1],
    ["/v1/avatar.webp?id=cache-check&size=240", 240, 2],
    ["/v1/avatar?tenant=public&id=cache-check&size=180", 180, 2],
  ]) {
    const width = await page.evaluate(async path => {
      const img = new Image();
      img.src = path;
      await img.decode();
      return img.naturalWidth;
    }, path);
    assert.equal(width, size, path);
    assert.equal(await renders(), expectedRenders, "origin render count for " + path);
  }
});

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
  const { base, endpoint } = await startService(t, local);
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
    if (path === "/v1/avatar.webp") {
      if (req.redirectedFrom()) errors.push("generator requested a noncanonical image");
      images.push(req.url());
    }
  });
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
  await page.waitForFunction(href => {
    const img = document.querySelector("#avatar-preview");
    return img.src === href && img.complete && img.naturalWidth === 512;
  }, direct.href);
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
  assert.equal(response.redirected, false);
  assert.equal(response.headers.get("content-type"), "image/webp");
  const downloadedBytes = await readFile(await file.path());
  assert.deepEqual(downloadedBytes, Buffer.from(await response.arrayBuffer()));
  const displayed = await preview.evaluate(img => img.currentSrc);
  assert.equal(displayed, "data:image/webp;base64," + downloadedBytes.toString("base64"));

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
  assert.equal(await embedded.locator("img").evaluate(async (img, base) => {
    img.src = base + "/avatar/cat/demo-42/webp";
    await img.decode();
    return img.naturalWidth;
  }, base), 256);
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

  await t.test("Wizard edits, quota countdown and automatic recovery", async t => {
    const editor = await browser.newPage({ viewport: { width: 1366, height: 960 } });
    t.after(() => editor.close());
    editor.setDefaultTimeout(7500);
    const requests = [];
    const failures = [];
    editor.on("pageerror", error => failures.push(error.message));
    let responseStatus = 200;
    await editor.route("**/v1/avatar.webp?*", route => {
      requests.push(new URL(route.request().url()).searchParams);
      if (responseStatus === 200) return route.continue();
      return route.fulfill({ status: responseStatus, headers: { "Retry-After": "2" } });
    });
    await editor.goto(base, { waitUntil: "networkidle" });
    const banner = editor.locator("#rate-limit-notice");
    const retry = editor.locator("#retry-preview");
    const lastImages = () => editor.locator("#avatar-preview, .example-card img").evaluateAll(
      images => images.map(img => [img.src, img.naturalWidth]));
    await editor.selectOption("#kind", "wizard");
    await editor.waitForFunction(() => document.querySelector("#avatar-preview").src.includes("kind=wizard"));
    // Let several changes reach the preview, but not a full gallery per change.
    const start = requests.length;
    for (const background of ["grid", "checkerboard", "starry", "ocean"]) {
      await editor.selectOption("#background", background);
      await editor.waitForFunction(value => {
        const img = document.querySelector("#avatar-preview");
        return new URL(img.src).searchParams.get("background") === value;
      }, background);
      await delay(175);
    }
    await editor.waitForFunction(() => [...document.querySelectorAll(".example-card img")].every(
      img => img.naturalWidth === 160 && img.src.includes("background=ocean")));
    assert.equal(requests.length - start, 4 + 12);
    const working = await lastImages();
    assert.equal(working.length, 13);
    responseStatus = 429;
    await editor.selectOption("#shape", "circle");
    await banner.waitFor();
    assert.equal(await editor.textContent("#retry-countdown"), "00:02");
    assert.equal(await retry.isVisible(), false);
    assert.equal(await editor.isEnabled("#copy-button"), true);
    assert.equal(await editor.getAttribute("#download-button", "href"), null);
    assert.equal(await editor.getAttribute("#open-button", "href"), null);
    const stopped = requests.length;
    await editor.fill("#identity", "new-wizard");
    await editor.selectOption("#size", "512");
    const finalUrl = await editor.textContent("#avatar-url");
    assert.equal(new URL(finalUrl).searchParams.get("id"), "new-wizard");
    await editor.waitForFunction(() => document.querySelector("#retry-countdown").textContent === "00:01");
    assert.deepEqual(await lastImages(), working);
    assert.equal(requests.length, stopped);
    responseStatus = 200;
    await banner.waitFor({ state: "hidden" });
    await editor.waitForFunction(href => {
      const img = document.querySelector("#avatar-preview");
      return img.naturalWidth === 512 && img.src === href &&
        [...document.querySelectorAll(".example-card img")].every(card =>
          card.naturalWidth === 160 && card.src.includes("id=new-wizard") && card.src.includes("shape=circle"));
    }, finalUrl);
    assert.equal(requests.length - stopped, 13);
    assert.equal(requests[stopped].get("kind"), "wizard");
    assert.equal(requests[stopped].get("size"), "512");
    assert.equal(await editor.locator("#download-button").evaluate(el => el.href), finalUrl);
    assert.equal(await editor.locator("#open-button").evaluate(el => el.href), finalUrl);
    assert.deepEqual(failures, []);
  });

  await t.test("a first-load quota stops the gallery and keeps a readable mobile timer", async t => {
    const mobile = await browser.newPage({ viewport: { width: 320, height: 680 } });
    t.after(() => mobile.close());
    mobile.setDefaultTimeout(5000);
    let requested = 0;
    await mobile.route("**/v1/avatar.webp?*", route => {
      requested++;
      return route.fulfill({ status: 429, headers: { "Retry-After": "65" } });
    });
    await mobile.goto(base + "/ar/");
    const banner = mobile.locator("#rate-limit-notice");
    await banner.waitFor();
    assert.match(await banner.textContent(), /[\u0600-\u06ff]/);
    assert.match(await mobile.textContent("#retry-countdown"), /^01:0[45]$/);
    assert.equal(await mobile.getAttribute("#retry-countdown", "dir"), "ltr");
    await mobile.locator("#example-grid").scrollIntoViewIfNeeded();
    const box = await banner.boundingBox();
    assert(box.x >= 0 && box.x + box.width <= 320 && box.y >= 0 && box.y < 680);
    assert.equal(await mobile.locator(".example-card img:visible").count(), 0);
    assert.equal(await mobile.locator(".example-title:visible").count(), 12);
    assert.equal(await mobile.isVisible("#retry-preview"), false);
    assert.equal(requested, 1);
  });

  await t.test("only 429 pauses the editor, including a limit reached by thumbnails", async t => {
    const editor = await browser.newPage({ viewport: { width: 1366, height: 960 } });
    t.after(() => editor.close());
    editor.setDefaultTimeout(6000);
    const banner = editor.locator("#rate-limit-notice");
    const retry = editor.locator("#retry-preview");
    const preview = editor.locator("#avatar-preview");
    const cards = editor.locator(".example-card img");
    await editor.goto(base, { waitUntil: "networkidle" });
    const initial = await preview.getAttribute("src");
    await editor.route("**/v1/avatar.webp?*", route => route.fulfill({
      status: 503, headers: { "Retry-After": "1" },
    }), { times: 1 });
    await editor.selectOption("#kind", "wizard");
    await retry.waitFor();
    assert.equal(await banner.isVisible(), false);
    assert.equal(await preview.getAttribute("src"), initial);
    await retry.click();
    await editor.waitForFunction(() => document.querySelector("#avatar-preview").src.includes("kind=wizard"));
    const original = await cards.evaluateAll(images => images.map(img => img.src));
    let blocked = true;
    await editor.route("**/v1/avatar.webp?*", route => {
      if (blocked && new URL(route.request().url()).searchParams.get("size") === "160") {
        return route.fulfill({ status: 429, headers: { "Retry-After": "1" } });
      }
      return route.continue();
    });
    await editor.selectOption("#background", "grid");
    await banner.waitFor();
    assert.match(await preview.getAttribute("src"), /background=grid/);
    assert.deepEqual(await cards.evaluateAll(images => images.map(img => img.src)), original);
    assert.equal(await retry.isVisible(), false);
    blocked = false;
    await banner.waitFor({ state: "hidden" });
    await editor.waitForFunction(() => [...document.querySelectorAll(".example-card img")].every(
      img => img.naturalWidth === 160 && img.src.includes("background=grid")));
  });
});
