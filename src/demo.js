(() => {
  "use strict";

  const byId = id => document.getElementById(id);
  const generator = document.querySelector(".generator");
  const identity = byId("identity");
  const tenant = byId("tenant");
  const version = byId("style-version");
  const kind = byId("kind");
  const size = byId("size");
  const accessory = byId("accessory");
  const expression = byId("expression");
  const preview = byId("avatar-preview");
  const retry = byId("retry-preview");
  const notice = byId("rate-limit-notice");
  const countdown = byId("retry-countdown");
  const url = byId("avatar-url");
  const download = byId("download-button");
  const open = byId("open-button");
  const copy = byId("copy-button");
  const copyStatus = byId("copy-status");
  const grid = byId("example-grid");
  const kinds = Array.from(kind.options);
  const pageSize = Number(grid.dataset.pageSize);
  const pages = Math.ceil(kinds.length / pageSize);
  const defaultSrc = open.getAttribute("href");
  const endpoint = new URL(open.href);
  let page = 0;
  let useExampleIds = identity.value === identity.defaultValue;
  let refreshTimer;
  let examplesTimer;
  let examplesVisible = !("IntersectionObserver" in window);
  let statusTimer;

  // Leave room for an initial burst, then pace this tab's edits within one
  // origin window. Other visitors may share the same IP, so 429 still wins.
  const limit = Number(notice.dataset.requestLimit);
  const windowSeconds = Number(notice.dataset.windowSeconds);
  const burst = limit / 4;
  const interval = windowSeconds * 1000 / (limit - burst);
  let credits = burst;
  let lastRefill = performance.now();
  const pending = new Map();
  let active = 0;
  let pumpTimer;

  // Explicit allow-list: the same style fields are safe for aggregate metrics.
  function styleFor(option) {
    const layers = option.dataset.supportsLayers === "true";
    return {
      kind: option.value,
      background: byId("background").value,
      accessory: layers ? accessory.value : "none",
      color: byId("color").value,
      expression: layers ? expression.value : "default",
      shape: byId("shape").value,
    };
  }

  function avatarUrl(option, pixels) {
    const query = new URLSearchParams(endpoint.searchParams);
    query.set("id", useExampleIds ? option.dataset.identity : identity.value.trim());
    query.set("tenant", tenant.value.trim() || tenant.defaultValue);
    const styleVersion = version.value.trim();
    if (styleVersion) query.set("style_version", styleVersion);
    for (const [field, value] of Object.entries(styleFor(option))) query.set(field, value);
    query.set("size", pixels);
    return endpoint.pathname + "?" + query;
  }

  function validateFields() {
    const limit = Number(identity.dataset.maxBytes);
    let valid = true;
    for (const input of [identity, tenant, version]) {
      const value = input.value.trim();
      const ok = input === identity
        ? value.length <= limit && new TextEncoder().encode(value).length <= limit
        : value.length <= Number(generator.dataset.namespaceLimit) && /^[a-zA-Z0-9_-]*$/.test(value);
      input.setAttribute("aria-invalid", String(!ok));
      byId(input.id + "-error").hidden = ok;
      if (!ok) valid = false;
    }
    return valid;
  }

  function clearFeedback() {
    clearTimeout(statusTimer);
    copyStatus.textContent = "";
  }

  function feedback(success) {
    clearFeedback();
    copyStatus.textContent = success ? generator.dataset.copied : generator.dataset.copyFailed;
    statusTimer = setTimeout(clearFeedback, 2200);
  }

  async function copyUrl() {
    const text = url.textContent;
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      if (text === url.textContent) feedback(true);
    } catch {
      if (text !== url.textContent) return;
      feedback(false);
      // Leave the actual URL selected for manual copy on restricted browsers.
      window.getSelection()?.selectAllChildren(url);
    }
  }

  function selectKind(option) {
    kind.value = option.value;
    if (useExampleIds) identity.value = option.dataset.identity;
    refresh();
  }

  function pauseForQuota(header) {
    const now = Date.now();
    const delay = /^\d+$/.test(header) ? Number(header) * 1000 : Date.parse(header) - now;
    const until = now + (Number.isSafeInteger(delay) ? Math.max(1000, delay) : windowSeconds * 1000);
    notice.hidden = false;
    retry.hidden = true;
    refresh();
    function tick() {
      const remaining = until - Date.now();
      if (remaining > 0) {
        const seconds = Math.ceil(remaining / 1000);
        countdown.textContent = [Math.floor(seconds / 60), seconds % 60]
          .map(n => String(n).padStart(2, "0")).join(":");
        setTimeout(tick, remaining % 1000 || 1000);
        return;
      }
      // Only one slot may be free at the window boundary. Start with the
      // latest preview and let the remaining thumbnails follow gradually.
      credits = 1;
      lastRefill = performance.now();
      notice.hidden = true;
      refresh();
    }
    tick();
  }

  function imageUrl(option) {
    return option ? avatarUrl(option, 160) : open.getAttribute("href");
  }

  function discardStale() {
    for (const [image, job] of pending) {
      if (image.isConnected && notice.hidden && !copy.disabled && job.src === imageUrl(job.option)) continue;
      job.controller?.abort();
      pending.delete(image);
    }
  }

  function enqueue(image, option) {
    const src = imageUrl(option);
    if (pending.has(image) || !src) return;
    if (image.getAttribute("src") === src && (!image.complete || image.naturalWidth)) return;
    pending.set(image, { src, option });
  }

  // A normal <img> error hides both the status and Retry-After. Fetch once
  // and decode offscreen, so a failed replacement never erases a good image.
  async function loadImage(image, { src, controller }) {
    const { signal } = controller;
    try {
      const response = await fetch(src, {
        signal, mode: "same-origin", priority: image === preview ? "high" : "low",
      });
      if (signal.aborted) return;
      if (response.status === 429) {
        pauseForQuota(response.headers.get("Retry-After"));
        return;
      }
      if (!response.ok || response.headers.get("Content-Type")?.split(";")[0] !== "image/webp") {
        throw new Error("Avatar unavailable");
      }
      const blob = await response.blob();
      const next = new Image();
      next.src = await new Promise((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(reader.result);
        reader.onerror = () => reject(reader.error);
        reader.readAsDataURL(blob);
      });
      await next.decode();
      if (signal.aborted) return;
      // Use the bytes we already have, keeping the public URL as the fallback.
      const changed = (image.getAttribute("src") ?? defaultSrc) !== src;
      image.srcset = next.src;
      image.src = src;
      image.hidden = false;
      if (image === preview) {
        preview.alt = kind.selectedOptions[0].textContent;
        if (changed) {
          window.hashavatarTelemetry?.avatar({
            ...styleFor(kind.selectedOptions[0]), size: Number(size.value),
          });
        }
      }
    } catch {
      if (!signal.aborted) retry.hidden = false;
    } finally {
      if (!signal.aborted) pending.delete(image);
      active--;
      pump();
    }
  }

  function pump() {
    clearTimeout(pumpTimer);
    if (!notice.hidden || copy.disabled || !pending.size) return;
    for (const image of [preview, ...grid.querySelectorAll("img")]) {
      const job = pending.get(image);
      if (!job || job.controller) continue;
      // Check the main response before spending more requests on the gallery.
      if (image !== preview && (!examplesVisible || pending.has(preview) || active >= 3)) break;
      const now = performance.now();
      credits = Math.min(burst, credits + (now - lastRefill) / interval);
      lastRefill = now;
      if (credits < 1) {
        pumpTimer = setTimeout(pump, Math.ceil((1 - credits) * interval));
        break;
      }
      credits--;
      active++;
      job.controller = new AbortController();
      loadImage(image, job);
    }
  }

  // Keep the buttons in place while editing so focus and clicks survive a refresh.
  function showPage(index) {
    page = (index + pages) % pages;
    const start = page * pageSize;
    const buttons = kinds.slice(start, start + pageSize).map(option => {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "example-card";
      button.value = option.value;
      button.addEventListener("click", () => {
        window.hashavatarTelemetry?.click("action", "preset-card");
        selectKind(option);
      });
      const image = new Image(160, 160);
      image.alt = "";
      image.loading = "lazy";
      image.fetchPriority = "low";
      const title = document.createElement("span");
      title.className = "example-title";
      title.textContent = option.textContent;
      button.setAttribute("aria-label", option.textContent + " " + grid.dataset.suffix);
      button.append(image, title);
      return button;
    });
    grid.replaceChildren(...buttons);
    discardStale();
    byId("example-page").textContent = (page + 1) + " / " + pages;
    renderExamples();
  }

  function renderExamples() {
    clearTimeout(examplesTimer);
    if (!examplesVisible || copy.disabled || !notice.hidden) return;
    for (const [index, button] of Array.from(grid.children).entries()) {
      const option = kinds[page * pageSize + index];
      button.setAttribute("aria-pressed", String(option.selected));
      enqueue(button.querySelector("img"), option);
    }
    pump();
  }

  function renderImages() {
    refreshTimer = 0;
    if (!open.hasAttribute("href")) return;
    retry.hidden = true;
    enqueue(preview);
    pump();
    // Let quick successive choices settle before requesting a page of thumbnails.
    clearTimeout(examplesTimer);
    examplesTimer = setTimeout(renderExamples, 600);
  }

  // Keep the actions current immediately, but never render every keystroke.
  function refresh(debounce = false) {
    clearTimeout(refreshTimer);
    clearTimeout(examplesTimer);
    const option = kind.selectedOptions[0];
    identity.placeholder = option.dataset.identity;
    accessory.disabled = expression.disabled = option.dataset.supportsLayers !== "true";
    const valid = validateFields();
    const src = valid ? avatarUrl(option, size.value) : "";
    const fullUrl = valid ? new URL(src, endpoint).href : "";
    if (fullUrl !== url.textContent) clearFeedback();
    url.textContent = fullUrl;
    copy.disabled = !valid;
    grid.inert = !valid;
    byId("preset-prev").disabled = byId("preset-next").disabled = pages <= 1 || !notice.hidden;
    for (const button of grid.children) {
      button.setAttribute("aria-pressed", String(button.value === option.value));
    }
    if (!valid || !notice.hidden) {
      open.removeAttribute("href");
      download.removeAttribute("href");
      discardStale();
      return;
    }
    open.href = download.href = src;
    discardStale();
    download.download = "hashavatar-" + kind.value + ".webp";
    if (debounce) refreshTimer = setTimeout(renderImages, 300);
    else renderImages();
  }

  retry.addEventListener("click", renderImages);
  copy.addEventListener("click", () => {
    window.hashavatarTelemetry?.click("action", "copy-url");
    copyUrl();
  });
  download.addEventListener("click", () => window.hashavatarTelemetry?.click("action", "download"));
  open.addEventListener("click", () => window.hashavatarTelemetry?.click("action", "open-raw"));

  for (const input of [identity, tenant, version]) {
    input.addEventListener("input", event => {
      if (input === identity) useExampleIds = !identity.value.trim();
      refresh(true);
      if (event.isComposing) clearTimeout(refreshTimer);
    });
    input.addEventListener("compositionend", () => refresh(true));
  }
  for (const select of generator.querySelectorAll("select")) {
    select.addEventListener("change", () => {
      if (select === kind) selectKind(kind.selectedOptions[0]);
      else refresh();
    });
  }
  for (const [direction, step] of [["prev", -1], ["next", 1]]) {
    const button = byId("preset-" + direction);
    button.addEventListener("click", () => {
      window.hashavatarTelemetry?.click("action", button.id);
      showPage(page + step);
    });
  }

  // On phones the examples are below the editor. Do not spend the visitor's
  // render budget on drafts they never scroll down to see.
  if ("IntersectionObserver" in window) {
    new IntersectionObserver(([entry]) => {
      examplesVisible = entry.isIntersecting;
      if (examplesVisible && !refreshTimer) renderExamples();
    }, { rootMargin: "120px" }).observe(grid);
  }
  refresh();
  showPage(0);
})();
