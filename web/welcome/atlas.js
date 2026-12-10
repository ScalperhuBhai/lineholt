(() => {
  const map = document.getElementById('atlas-window');
  const play = document.getElementById('trace-map');
  const trace = map.querySelector('.map-fire-line');
  const reduce = matchMedia('(prefers-reduced-motion: reduce)');
  let observer;

  function reset() {
    map.classList.remove('tracing');
    play.textContent = 'Trace perimeter';
  }
  function run() {
    if (map.classList.contains('tracing')) {
      reset();
      return;
    }
    if (reduce.matches) return;
    map.classList.add('tracing');
    play.textContent = 'Show result';
  }
  function configure() {
    observer?.disconnect();
    reset();
    play.hidden = reduce.matches;
    if (reduce.matches || !('IntersectionObserver' in window)) return;
    observer = new IntersectionObserver(entries => {
      if (entries.some(entry => entry.isIntersecting)) {
        observer.disconnect();
        run();
      }
    }, {threshold:.65});
    observer.observe(map);
  }
  trace.addEventListener('animationend', reset);
  play.addEventListener('click', () => { observer?.disconnect(); run(); });
  reduce.addEventListener('change', configure);
  configure();
})();
