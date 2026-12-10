(() => {
  const legacyRoutes = new Set(['#market', '#practice', '#placement', '#account', '#events', '#create']);
  function openLegacyRoute() {
    if (!legacyRoutes.has(location.hash) && !/^#event\/[a-f0-9]{24}$/.test(location.hash)) return false;
    if (location.hash === '#practice') {
      location.replace('#practice-feed');
      return false;
    }
    location.replace('./terminal/' + location.search + location.hash);
    return true;
  }
  if (openLegacyRoute()) return;
  addEventListener('hashchange', openLegacyRoute);
  const key = 'lineholt.theme';
  function saved() {
    try { return localStorage.getItem(key) === 'dark' ? 'dark' : 'light'; }
    catch { return 'light'; }
  }
  function paint(value) {
    document.documentElement.dataset.theme = value;
    document.querySelector('[name="theme-color"]').content = '#142b23';
    const button = document.getElementById('theme');
    if (button) {
      button.hidden = false;
      const action = value === 'dark' ? 'Switch to light theme' : 'Switch to dark theme';
      button.setAttribute('aria-label',action);
      const label = button.querySelector('[data-theme-action]');
      if (label) label.textContent = action;
    }
  }
  paint(saved());
  addEventListener('DOMContentLoaded', () => {
    paint(saved());
    const rate = document.getElementById('desk-rate');
    if (rate) {
      const dollars = new Intl.NumberFormat('en-US', {style:'currency', currency:'USD', maximumFractionDigits:0});
      const updateQuote = () => {
        const ratePercent = (rate.valueAsNumber / 100).toFixed(2);
        const line = Math.round(300000 * rate.valueAsNumber / 10000);
        document.getElementById('rate-view').textContent = ratePercent + '%';
        document.getElementById('line-cost').textContent = dollars.format(line);
        document.getElementById('total-cost').textContent = dollars.format(22000 + line);
        rate.setAttribute('aria-valuetext', ratePercent + ' percent');
      };
      rate.addEventListener('input', updateQuote);
      updateQuote();
      rate.closest('.rate-control').hidden = false;
    }
    document.getElementById('theme').addEventListener('click', () => {
      const next = document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark';
      try { localStorage.setItem(key, next); } catch {}
      paint(next);
    });
  });
  addEventListener('pageshow', () => paint(saved()));
  addEventListener('storage', event => { if (event.key === key) paint(saved()); });
})();
