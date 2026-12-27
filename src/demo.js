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
  const url = byId("avatar-url");
  const download = byId("download-button");
  const open = byId("open-button");
  const copy = byId("copy-button");
  const copyStatus = byId("copy-status");
  const grid = byId("example-grid");
  const kinds = Array.from(kind.options);
  const pageSize = Number(grid.dataset.pageSize);
  const pages = Math.ceil(kinds.length / pageSize);
  const endpoint = new URL(preview.src);
  let page = 0;
  let useExampleIds = identity.value === identity.defaultValue;
  let refreshTimer;
  let examplesTimer;
  let examplesVisible = !("IntersectionObserver" in window);
  let statusTimer;
  let previewChanged = false;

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
    byId("example-page").textContent = (page + 1) + " / " + pages;
    renderExamples();
  }

  function renderExamples() {
    if (!examplesVisible || copy.disabled) return;
    for (const [index, button] of Array.from(grid.children).entries()) {
      const option = kinds[page * pageSize + index];
      button.setAttribute("aria-pressed", String(option.selected));
      const image = button.querySelector("img");
      const src = avatarUrl(option, 160);
      if (image.getAttribute("src") !== src || (image.complete && !image.naturalWidth)) image.src = src;
    }
  }

  function renderImages() {
    refreshTimer = 0;
    const src = open.getAttribute("href");
    if (!src) return;
    if (preview.getAttribute("src") !== src || preview.hidden) {
      retry.hidden = true;
      preview.hidden = false;
      preview.alt = kind.selectedOptions[0].textContent;
      previewChanged = true;
      preview.src = src;
    }
    // Let quick successive choices settle before requesting a page of thumbnails.
    examplesTimer = setTimeout(renderExamples, 150);
  }

  // Keep the actions current immediately, but never render every keystroke.
  function refresh(debounce = false) {
    clearTimeout(refreshTimer);
    clearTimeout(examplesTimer);
    const option = kind.selectedOptions[0];
    identity.placeholder = option.dataset.identity;
    accessory.disabled = expression.disabled = option.dataset.supportsLayers !== "true";
    const valid = validateFields();
    const src = valid ? avatarUrl(option, size.value) : null;
    if (src !== open.getAttribute("href")) clearFeedback();
    copy.disabled = !valid;
    grid.inert = !valid;
    if (!valid) {
      open.removeAttribute("href");
      download.removeAttribute("href");
      url.textContent = "";
      return;
    }
    open.href = download.href = src;
    for (const button of grid.children) {
      button.setAttribute("aria-pressed", String(button.value === option.value));
    }
    download.download = "hashavatar-" + kind.value + ".webp";
    url.textContent = open.href;
    if (debounce) refreshTimer = setTimeout(renderImages, 300);
    else renderImages();
  }

  preview.addEventListener("load", () => {
    if (!previewChanged || preview.src !== open.href) return;
    previewChanged = false;
    window.hashavatarTelemetry?.avatar({
      ...styleFor(kind.selectedOptions[0]),
      size: Number(size.value),
    });
  });
  function previewFailed() {
    preview.hidden = true;
    retry.hidden = false;
  }
  preview.addEventListener("error", previewFailed);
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
    button.disabled = pages <= 1;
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
  if (preview.complete && !preview.naturalWidth) previewFailed();
})();
