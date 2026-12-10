(() => {
  const tour = document.getElementById('terminal-tour');
  if (!tour) return;

  const nav = tour.querySelector('.tour-nav');
  const tabs = Array.from(nav.querySelectorAll('[data-tour-choice]'));
  const panels = tabs.map(tab => tour.querySelector(`#tour-view-${tab.dataset.tourChoice}`));
  const narrow = matchMedia('(max-width: 860px)');
  let current = 0;
  let embedded = {};
  const mapping = document.getElementById('tour-embedded-assets');
  if (mapping) {
    try { embedded = JSON.parse(mapping.textContent) || {}; } catch { /* Use normal hosted assets. */ }
  }

  function asset(path) {
    const inline = embedded[path];
    return typeof inline === 'string' && inline.startsWith('data:image/webp;base64,') ? inline : path;
  }

  function showImage(panel) {
    const frame = panel.querySelector('.tour-screen');
    const existing = frame.querySelector('picture');
    const picture = existing || frame.querySelector('template').content.firstElementChild.cloneNode(true);
    const theme = document.documentElement.dataset.theme === 'light' ? 'light' : 'dark';
    const prefix = `./welcome/tour/${panel.dataset.tourView}-${theme}-`;
    const source = picture.querySelector('source');
    const img = picture.querySelector('img');
    const mobile = asset(prefix + 'mobile.webp');
    const wide = asset(prefix + 'wide.webp');
    const candidates = [[source, 'srcset', mobile], [img, 'src', wide]];
    // Updating the active candidate first avoids fetching the previous theme at a desktop breakpoint.
    if (!matchMedia(source.media).matches) candidates.reverse();
    for (const [element, attribute, value] of candidates) {
      if (element.getAttribute(attribute) !== value) element.setAttribute(attribute, value);
    }
    if (!existing) frame.append(picture);
  }

  function select(index, focus = false) {
    current = index;
    showImage(panels[current]);
    tabs.forEach((tab, i) => {
      const selected = i === current;
      tab.tabIndex = selected ? 0 : -1;
      tab.setAttribute('aria-selected', String(selected));
      tab.classList.toggle('is-current', selected);
      panels[i].hidden = !selected;
    });
    if (focus) tabs[current].focus({preventScroll:true});
  }

  function orientation() {
    nav.setAttribute('aria-orientation', narrow.matches ? 'horizontal' : 'vertical');
  }

  nav.setAttribute('role', 'tablist');
  tabs.forEach((tab, index) => {
    const panel = panels[index];
    tab.setAttribute('role', 'tab');
    tab.setAttribute('aria-controls', panel.id);
    panel.setAttribute('role', 'tabpanel');
    panel.setAttribute('aria-labelledby', tab.id);
    panel.tabIndex = 0;
    tab.addEventListener('click', event => {
      if (event.button || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
      event.preventDefault();
      select(index);
    });
  });
  nav.addEventListener('keydown', event => {
    if (!tabs.includes(event.target) || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    const previous = narrow.matches ? 'ArrowLeft' : 'ArrowUp';
    const next = narrow.matches ? 'ArrowRight' : 'ArrowDown';
    const index = tabs.indexOf(event.target);
    let target;
    if (event.key === previous) target = (index + tabs.length - 1) % tabs.length;
    else if (event.key === next) target = (index + 1) % tabs.length;
    else if (event.key === 'Home') target = 0;
    else if (event.key === 'End') target = tabs.length - 1;
    else if (event.key === ' ') target = index;
    else return;
    event.preventDefault();
    select(target, true);
  });
  orientation();
  narrow.addEventListener('change', orientation);
  select(0);
  new MutationObserver(() => showImage(panels[current])).observe(document.documentElement, {
    attributes:true, attributeFilter:['data-theme']
  });
})();
