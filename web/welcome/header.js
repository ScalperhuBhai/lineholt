(() => {
  function setupNavigation(menu) {
    const summary = menu.querySelector('summary');
    const panel = menu.querySelector('.lh-menu-panel');
    const mast = menu.closest('.lh-mast-row');
    mast.closest('header').classList.add('has-nav-script');
    const nav = mast.querySelector('.lh-mast-nav');
    const line = nav.querySelector('.lh-nav-line');
    const links = [...nav.querySelectorAll('a[href^="#"]')];
    const sections = [...new Set(links.map(link => document.getElementById(link.hash.slice(1))).filter(Boolean))];
    const compact = matchMedia('(max-width:980px)');
    let refreshIndicator = () => {};

    menu.addEventListener('click', event => {
      const link = event.target.closest('a[href^="#"]');
      if (!link || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      const target = document.getElementById(link.hash.slice(1));
      if (target) {
        menu.open = false;
        target.tabIndex = -1;
        target.focus({preventScroll:true});
      }
    });
    document.addEventListener('pointerdown', event => {
      if (menu.open && !menu.contains(event.target)) menu.open = false;
    });
    menu.addEventListener('focusout', event => {
      if (event.relatedTarget && !menu.contains(event.relatedTarget)) menu.open = false;
    });
    document.addEventListener('keydown', event => {
      if (event.key === 'Escape' && menu.open) {
        menu.open = false;
        summary.focus({preventScroll:true});
      }
    });
    compact.addEventListener('change', () => {
      if (menu.open && menu.contains(document.activeElement)) summary.focus({preventScroll:true});
      menu.open = false;
    });

    if ('IntersectionObserver' in window) {
      let observer;
      let observedHeight;
      const update = () => {
        if (innerHeight === observedHeight) return;
        observedHeight = innerHeight;
        observer?.disconnect();
        const guide = Math.round(innerHeight * .22);
        const bottom = Math.max(0,innerHeight - guide - 2);
        const visible = new Set();
        observer = new IntersectionObserver(entries => {
          for (const entry of entries) {
            if (entry.isIntersecting) visible.add(entry.target);
            else visible.delete(entry.target);
          }
          const section = [...visible].sort((a,b) => b.offsetTop - a.offsetTop)[0];
          for (const link of links) {
            if (section && link.hash === '#' + section.id) link.setAttribute('aria-current','location');
            else link.removeAttribute('aria-current');
          }
          refreshIndicator();
        }, {rootMargin:`-${guide}px 0px -${bottom}px 0px`});
        sections.forEach(section => observer.observe(section));
      };
      update();
      window.addEventListener('resize',update);
    }

    if (!window.gsap) return;
    const motion = gsap.matchMedia();
    motion.add('(prefers-reduced-motion:no-preference)', () => {
      let entrance;
      const reveal = () => {
        entrance?.revert();
        entrance = menu.open ? gsap.from(panel, {y:-7, opacity:.65, duration:.2, ease:'power2.out', clearProps:'transform,opacity'}) : null;
      };
      menu.addEventListener('toggle', reveal);
      return () => {
        menu.removeEventListener('toggle', reveal);
        entrance?.revert();
      };
    });
    motion.add('(min-width:981px) and (prefers-reduced-motion:no-preference)', () => {
      let hovered;
      let placed = false;
      mast.classList.add('has-nav-motion');
      const place = () => {
        const item = nav.querySelector('.lh-nav-item:focus-visible') || hovered ||
          (menu.open ? summary : nav.querySelector('.lh-direct[aria-current]'));
        if (!item) {
          gsap.to(line, {opacity:0, duration:.12, overwrite:true});
          placed = false;
          return;
        }
        const box = item.getBoundingClientRect();
        const pad = parseFloat(getComputedStyle(item).paddingLeft);
        const pos = {x:box.left - mast.getBoundingClientRect().left + pad, scaleX:Math.max(1,box.width - 2 * pad)};
        if (!placed) gsap.set(line, pos);
        gsap.to(line, {...pos, opacity:1, duration:.2, ease:'power2.out', overwrite:true});
        placed = true;
      };
      const point = event => {
        hovered = event.target.closest('.lh-nav-item');
        place();
      };
      const leave = () => { hovered = null; place(); };
      const afterFocus = () => queueMicrotask(place);
      const dimensions = new ResizeObserver(place);
      dimensions.observe(nav);
      refreshIndicator = place;
      nav.addEventListener('pointerover', point);
      nav.addEventListener('pointerleave', leave);
      nav.addEventListener('focusin', place);
      nav.addEventListener('focusout', afterFocus);
      menu.addEventListener('toggle', place);
      return () => {
        refreshIndicator = () => {};
        dimensions.disconnect();
        nav.removeEventListener('pointerover', point);
        nav.removeEventListener('pointerleave', leave);
        nav.removeEventListener('focusin', place);
        nav.removeEventListener('focusout', afterFocus);
        menu.removeEventListener('toggle', place);
        gsap.killTweensOf(line);
        line.style.removeProperty('transform');
        line.style.removeProperty('opacity');
        mast.classList.remove('has-nav-motion');
      };
    });
  }
  const menu = document.querySelector('.lh-directory');
  if (menu) setupNavigation(menu);
})();
