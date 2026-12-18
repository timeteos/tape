// Behaviour shared by every language version of the page. Words come from
// the page's `lang` and from the markup, so each page stays plain HTML.
const lang = document.documentElement.lang;

// How long I've been using Tape, counted from 10 December 2026, to the second.
const durations = {
  en: { and: "and", units: [["day", "days"], ["hour", "hours"], ["minute", "minutes"], ["second", "seconds"]] },
  fr: { and: "et", units: [["jour", "jours"], ["heure", "heures"], ["minute", "minutes"], ["seconde", "secondes"]] },
}[lang];
const usingFor = document.getElementById("using-tape-for");
const since = new Date(2026, 11, 10);
const plural = new Intl.PluralRules(lang);
function showUsingFor() {
  let left = Math.max(0, Math.floor((Date.now() - since) / 1000));
  const parts = [86400, 3600, 60, 1].map((size, i) => {
    const count = Math.floor(left / size);
    left -= count * size;
    const [one, other] = durations.units[i];
    return `${count}\u00a0${plural.select(count) === "one" ? one : other}`;
  });
  usingFor.textContent = `${parts.slice(0, -1).join(", ")} ${durations.and} ${parts.at(-1)}`;
}
showUsingFor();
setInterval(showUsingFor, 1000);

// Screenshots open full screen over the page instead of navigating to
// the file; clicking the image switches between fitted and full size.
// Modified clicks still follow the link, and so does the page without JS.
const viewer = document.querySelector(".viewer");
const large = viewer.querySelector("img");
for (const link of document.querySelectorAll("a.screen")) {
  link.addEventListener("click", (event) => {
    if (event.button || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    const preview = link.querySelector("img");
    viewer.classList.remove("zoomed");
    viewer.classList.toggle("viewer-phone", link.classList.contains("phone"));
    // Show the preview at once, then swap in the full-size file once it has loaded.
    large.src = preview.currentSrc;
    large.alt = preview.alt;
    const full = new Image();
    full.src = link.href;
    full.decode().then(() => { if (large.alt === preview.alt) large.src = full.src; }, () => {});
    viewer.showModal();
  });
}
large.addEventListener("click", (event) => {
  const x = event.offsetX / large.clientWidth;
  const y = event.offsetY / large.clientHeight;
  if (viewer.classList.toggle("zoomed")) {
    // Keep the clicked point in the middle of the screen.
    viewer.scrollLeft = x * large.offsetWidth - viewer.clientWidth / 2;
    viewer.scrollTop = y * large.offsetHeight - viewer.clientHeight / 2;
  }
});
viewer.addEventListener("click", (event) => {
  if (event.target !== large) viewer.close();
});

// Tick off an Android step once its link has been opened.
for (const link of document.querySelectorAll(".guide a")) {
  link.addEventListener("click", () => link.closest("li").classList.add("done"));
}

// Copy buttons: their other labels are in `data-copied` and `data-fallback`.
for (const button of document.querySelectorAll("[data-copy]")) {
  const label = button.textContent;
  button.addEventListener("click", async () => {
    const target = document.getElementById(button.dataset.copy);
    try {
      await navigator.clipboard.writeText(target.textContent);
      button.textContent = button.dataset.copied;
    } catch {
      getSelection().selectAllChildren(target);
      button.textContent = button.dataset.fallback;
    }
    setTimeout(() => (button.textContent = label), 2000);
  });
}
