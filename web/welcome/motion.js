(() => {
  const reduce = matchMedia('(prefers-reduced-motion: reduce)');
  const desktop = matchMedia('(min-width: 850px) and (hover: hover) and (pointer: fine)');
  let observer, scroll, frame, animation;

  function enter() {
    if (reduce.matches || !window.gsap || animation) return;
    animation = gsap.context(() => {
      gsap.from('.lh-intro > *, .lh-terminal', {y:10, opacity:.8, duration:.55, stagger:.045, ease:'power2.out', clearProps:'transform,opacity'});
    });
    if (!('IntersectionObserver' in window)) return;
    observer = new IntersectionObserver(entries => {
      for (const {target, isIntersecting} of entries) {
        if (!isIntersecting) continue;
        observer.unobserve(target);
        animation.add(() => gsap.from(target, {y:12, opacity:.87, duration:.48, ease:'power2.out', clearProps:'transform,opacity'}));
      }
    }, {threshold:.12});
    document.querySelectorAll('[data-reveal]').forEach(element => observer.observe(element));
  }
  function step(time) {
    if (!scroll || document.hidden) return;
    scroll.raf(time);
    frame = requestAnimationFrame(step);
  }
  function sync() {
    cancelAnimationFrame(frame);
    if (reduce.matches) {
      observer?.disconnect();
      animation?.revert();
      animation = null;
    } else if (!document.hidden) enter();
    if (reduce.matches || !desktop.matches || !window.Lenis) {
      scroll?.destroy();
      scroll = null;
      return;
    }
    scroll ||= new Lenis({autoRaf:false, smoothWheel:true, syncTouch:false, duration:.72});
    if (!document.hidden) frame = requestAnimationFrame(step);
  }
  function stopWheelForKeyboard(event) {
    if (!scroll || !['Tab','ArrowUp','ArrowDown','PageUp','PageDown','Home','End',' '].includes(event.key)) return;
    scroll.scrollTo(window.scrollY, {immediate:true});
  }
  document.addEventListener('keydown', stopWheelForKeyboard);
  document.addEventListener('visibilitychange', sync);
  desktop.addEventListener('change', sync);
  reduce.addEventListener('change', sync);
  addEventListener('pagehide', () => {cancelAnimationFrame(frame); scroll?.destroy(); scroll = null;});
  addEventListener('pageshow', sync);
  sync();
})();
