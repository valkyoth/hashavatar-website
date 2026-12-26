(() => {
  const menu = document.querySelector(".language-switcher");
  const trigger = menu.querySelector("summary");
  const search = menu.querySelector(".language-search");
  const list = menu.querySelector(".language-list");
  const links = Array.from(list.querySelectorAll("a"));
  const empty = menu.querySelector(".language-empty");
  const fold = value => value.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "");
  let names;

  // Build the search index only if the visitor actually searches.
  function indexNames() {
    const display = Intl.DisplayNames && new Intl.DisplayNames(document.documentElement.lang, { type: "language" });
    return links.map(link => fold([link.textContent, link.lang, display?.of(link.lang)].join(" ")));
  }

  search.addEventListener("input", () => {
    const query = fold(search.value.trim());
    if (query && !names) names = indexNames();
    links.forEach((link, index) => {
      link.hidden = !!query && !names[index].includes(query);
    });
    empty.hidden = links.some(link => !link.hidden);
    list.scrollTop = 0;
  });
  menu.addEventListener("toggle", () => {
    if (menu.open) {
      // The toggle event is queued. A fast keyboard user may already be in the list.
      if (!list.contains(document.activeElement)) search.focus();
    } else {
      search.value = "";
      search.dispatchEvent(new Event("input"));
    }
  });
  menu.addEventListener("keydown", event => {
    if (!menu.open || event.isComposing) return;
    if (event.key === "Escape") {
      event.preventDefault();
      menu.open = false;
      trigger.focus();
    } else if (event.target === search && event.key === "ArrowDown") {
      event.preventDefault();
      links.find(link => !link.hidden)?.focus();
    } else if (event.target === search && event.key === "Enter") {
      const matches = links.filter(link => !link.hidden);
      if (matches.length === 1) matches[0].click();
    }
  });
  document.addEventListener("click", event => {
    if (!menu.contains(event.target)) menu.open = false;
  });
})();
