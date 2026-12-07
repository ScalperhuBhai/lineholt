const mapAsset = name => new URL(name, import.meta.url).href;
const namespace = 'http://www.w3.org/2000/svg';
const createSvg = (tag, attributes = {}) => {
  const element = document.createElementNS(namespace, tag);
  Object.entries(attributes).forEach(([key, value]) => element.setAttribute(key, value));
  return element;
};
const pathFrom = (points, close = false) => 'M' + points.map(p => p.join(',')).join('L') + (close ? 'Z' : '');
const textNode = (value, attrs) => {
  const element = createSvg('text', attrs);
  element.textContent = value;
  return element;
};
const target = [720, 480];
const zoomLevels = [1, 1.42, 2, 2.8, 4];
const geometryURL = mapAsset('cartography.json');
let geometryRequest;
function getGeometry() {
  if (!geometryRequest) {
    geometryRequest = fetch(geometryURL, { credentials: 'same-origin' })
      .then(response => { if (!response.ok) throw new Error('Map unavailable'); return response.json(); })
      .catch(error => { geometryRequest = undefined; throw error; });
  }
  return geometryRequest;
}
const roadLabels = [
  ['Roundup Way', 585, 203, -1], ['Picketwire Rd', 252, 693, 0],
  ['Rock Springs Rd', 605, 156, -17], ['Central Rd', 1141, 430, -89],
  ['Sagebrush St', 177, 430, -88], ['Buena Vista St', 948, 280, -90],
  ['Rock Hill Dr', 849, 401, 0], ['Mesa Vista St', 757, 337, -89],
  ['Valley View Rd', 1175, 481, 0], ['Buckbrush Ln', 854, 228, -89],
  ['Yucca St', 272, 355, -90], ['Pioneer Rd', 658, 166, -89],
];
const icons = {
  plus:'<path d="M8 3v10M3 8h10"/>',
  minus:'<path d="M3 8h10"/>',
  fit:'<path d="M6 2.5H2.5V6M10 2.5h3.5V6M13.5 10v3.5H10M6 13.5H2.5V10"/>',
};

class LineholtFireMap extends HTMLElement {
  constructor() {
    super();
    this.attachShadow({mode: 'open'});
    this.center = [...target];
    this.zoomIndex = 0;
    this.base = 'terrain';
    this.syncTheme = () => {
      this.dataset.mapTheme = document.documentElement.dataset.theme === 'light' ? 'light' : 'dark';
    };
    this.themeObserver = new MutationObserver(this.syncTheme);
    this.layers = { zone: true, perimeter: true };
    this.shadowRoot.innerHTML = `
      <link rel="stylesheet" href="${mapAsset('map.css')}">
      <div class="frame">
        <svg class="viewport" role="group" aria-roledescription="interactive map" tabindex="0"
          aria-label="Mesa wildfire perimeter and study zone near Apple Valley, California" aria-describedby="map-keys" preserveAspectRatio="none"></svg>
        <span class="visually-hidden" id="map-keys">Arrow keys pan, plus and minus zoom, and Home restores the initial map extent.</span>
        <div class="controls basemap" role="group" aria-label="Basemap">
          <button type="button" data-base="terrain" aria-pressed="true"><svg viewBox="0 0 16 16" aria-hidden="true"><path d="m1.5 12.5 4.7-8 2.6 4.4 1.8-2.7 3.9 6.3z"/></svg>Terrain</button>
          <button type="button" data-base="aerial" aria-pressed="false"><svg viewBox="0 0 16 16" aria-hidden="true"><path d="m2 6 6-3.5L14 6l-6 3.5zM2.4 9l5.6 3.2L13.6 9"/></svg>Aerial</button>
        </div>
        <div class="compass" aria-hidden="true">N<svg viewBox="0 0 12 18"><path class="needle" stroke-width=".6" d="M6 1 11.5 16.5 6 13.6z"/><path class="heel" stroke-width=".7" d="M6 1 .5 16.5 6 13.6z"/></svg></div>
        <div class="controls zoom" role="group" aria-label="Map navigation">
          <button type="button" data-zoom="in" aria-label="Zoom in" title="Zoom in"><svg viewBox="0 0 16 16">${icons.plus}</svg></button>
          <button type="button" data-zoom="out" aria-label="Zoom out" title="Zoom out"><svg viewBox="0 0 16 16">${icons.minus}</svg></button>
          <button type="button" data-zoom="fit" aria-label="Reset map extent" title="Reset map extent"><svg viewBox="0 0 16 16">${icons.fit}</svg></button>
        </div>
        <div class="scale-panel" aria-hidden="true"><span></span><svg><path fill="none" stroke="currentColor" stroke-width="1.6"/></svg></div>
        <a class="credit" target="_blank" rel="noopener noreferrer" href="${mapAsset('sources.txt')}" aria-label="View map sources and geographic methods (opens in a new tab)">
          <span class="map-source">USGS 3DEP</span> · Census · NIFC
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M6 3H3v10h10v-3M8 3h5v5M13 3 7 9"/></svg>
        </a>
        <div class="status" role="status"><span>Loading terrain…</span><button type="button" data-retry hidden>Retry</button></div>
      </div>
      <div class="legend" role="group" aria-label="Map layers">
        <button type="button" data-layer="zone" aria-pressed="true" title="Toggle study zone"><span class="swatch"></span>Study zone</button>
        <button type="button" data-layer="perimeter" aria-pressed="true" title="Toggle archived fire perimeter"><span class="swatch fire"></span>Fire perimeter</button>
        <time datetime="2026-03-29">29 Mar 2026</time>
      </div>`;
    this.svg = this.shadowRoot.querySelector('.viewport');
    this.frame = this.shadowRoot.querySelector('.frame');
    this.resize = new ResizeObserver(() => this.draw());
    this.shadowRoot.addEventListener('click', event => {
      const button = event.target.closest('button');
      if (!button) return;
      if (button.hasAttribute('data-retry')) {
        this.loadGeometry();
        return;
      }
      if (button.dataset.base) this.base = button.dataset.base;
      if (button.dataset.layer) this.layers[button.dataset.layer] = !this.layers[button.dataset.layer];
      if (button.dataset.zoom) this.adjustZoom(button.dataset.zoom);
      this.draw();
    });
    this.svg.addEventListener('keydown', e => {
      if (!this.pixelScale) return;
      const delta = 42 / this.pixelScale;
      const keys = {ArrowUp:[0,-delta],ArrowDown:[0,delta],ArrowLeft:[-delta,0],ArrowRight:[delta,0]};
      if (keys[e.key]) {
        e.preventDefault();this.center[0] += keys[e.key][0];this.center[1] += keys[e.key][1];
      } else if (['+', '=', '-', 'Home'].includes(e.key)) {
        e.preventDefault();this.adjustZoom(e.key === 'Home' ? 'fit' : e.key === '-' ? 'out' : 'in');
      } else return;
      this.draw();
    });
    this.svg.addEventListener('pointerdown', e => {
      if (e.button !== 0 || !e.isPrimary || !this.pixelScale) return;
      this.drag = [e.pointerId,e.clientX,e.clientY,...this.center];
      this.svg.setPointerCapture(e.pointerId);
    });
    this.svg.addEventListener('pointermove', e => {
      if (!this.drag || this.drag[0] !== e.pointerId) return;
      this.center = [this.drag[3] - (e.clientX - this.drag[1])/this.pixelScale,
                     this.drag[4] - (e.clientY - this.drag[2])/this.pixelScale];
      this.draw();
    });
    this.svg.addEventListener('lostpointercapture', () => { this.drag = null; });
  }
  connectedCallback() {
    this.syncTheme();
    this.themeObserver.observe(document.documentElement, {attributes:true, attributeFilter:['data-theme']});
    this.resize.observe(this.svg);
    if (this.data) this.draw();
    else this.loadGeometry();
  }
  disconnectedCallback() {
    this.resize.disconnect();
    this.themeObserver.disconnect();
    this.drag = null;
  }
  async loadGeometry() {
    const status = this.shadowRoot.querySelector('.status');
    const message = status.querySelector('span');
    const retry = status.querySelector('button');
    const buttons = this.shadowRoot.querySelectorAll('.controls button, .legend button');
    status.hidden = false;
    message.textContent = 'Loading terrain…';
    retry.hidden = true;
    buttons.forEach(button => { button.disabled = true; });
    try {
      this.data = await getGeometry();
      buttons.forEach(button => { button.disabled = false; });
      status.hidden = true;
      this.draw();
    } catch {
      message.textContent = 'Map unavailable.';
      retry.hidden = false;
    }
  }
  adjustZoom(what) {
    if (what === 'fit') { this.center = [...target]; this.zoomIndex = 0; }
    else this.zoomIndex = Math.max(0, Math.min(zoomLevels.length - 1, this.zoomIndex + (what === 'in' ? 1 : -1)));
  }
  draw() {
    if (!this.data || !this.isConnected) return;
    const {width, height} = this.svg.getBoundingClientRect();
    if (width < 1 || height < 1) return;
    const scale = Math.max(width / this.data.width, height / this.data.height) * zoomLevels[this.zoomIndex];
    this.pixelScale = scale;
    const w = width / scale, h = height / scale;
    const clamp = (v, a, b) => Math.max(a, Math.min(v,b));
    this.center = [clamp(this.center[0], w/2, this.data.width-w/2),
                   clamp(this.center[1], h/2, this.data.height-h/2)];
    const x = this.center[0] - w/2, y = this.center[1] - h/2;
    this.svg.setAttribute('viewBox', [x,y,w,h].join(' '));
    this.svg.classList.toggle('zoomed', this.zoomIndex > 0);
    // Geometry and rasters share the same north-up Web Mercator grid.
    if (!this.raster) this.buildLayers();
    if (this.frame.dataset.base !== this.base) {
      this.frame.dataset.base = this.base;
      this.raster.setAttribute('href', mapAsset(this.base === 'aerial' ? 'aerial.webp' : 'terrain.webp'));
    }
    const q = selector => this.shadowRoot.querySelector(selector);
    this.shadowRoot.querySelectorAll('[data-base]').forEach(el => el.setAttribute('aria-pressed', String(el.dataset.base === this.base)));
    this.shadowRoot.querySelectorAll('[data-layer]').forEach(el => {
      const on = this.layers[el.dataset.layer];el.setAttribute('aria-pressed',String(on));
      this[el.dataset.layer+'Layer'].setAttribute('visibility',on ? 'visible' : 'hidden');
    });
    q('[data-zoom=out]').disabled = this.zoomIndex === 0;
    q('[data-zoom=in]').disabled = this.zoomIndex === zoomLevels.length - 1;
    const source = q('.map-source');
    source.textContent = this.base === 'aerial' ? 'USDA NAIP / USGS' : 'USGS 3DEP';
    const armLength = 8 / scale;
    const [west, south] = this.data.zone[0];
    const [east, north] = this.data.zone[2];
    this.corners.setAttribute('d', [
      ['M', west, north+armLength, 'v', -armLength, 'h', armLength],
      ['M', east-armLength, north, 'h', armLength, 'v', armLength],
      ['M', east, south-armLength, 'v', armLength, 'h', -armLength],
      ['M', west+armLength, south, 'h', -armLength, 'v', -armLength],
    ].flat().join(' '));
    const units = 1 / scale;
    this.roadLabels.setAttribute('font-size',11 * units);
    this.roadLabels.setAttribute('stroke-width',2.5 * units);
    this.roadLabels.querySelectorAll('[data-min]').forEach(el=>el.setAttribute('visibility',this.zoomIndex < Number(el.dataset.min) ? 'hidden':'visible'));
    this.zoneCaption.setAttribute('font-size',10.5 * units);
    this.zoneCaption.setAttribute('stroke-width',2 * units);
    this.zoneCaption.setAttribute('letter-spacing',1.2 * units);
    this.zoneCaption.setAttribute('x',this.data.zone[3][0]+10*units);
    this.zoneCaption.setAttribute('y',this.data.zone[3][1]+18*units);
    this.pin.setAttribute('transform',`translate(721 478) scale(${units})`);
    const groundMetresPerPx = this.data.pixelSize3857 * Math.cos(34.41575 * Math.PI / 180) * units;
    const distance = [25,50,100,200,500,1000].filter(n=>n/groundMetresPerPx <= Math.min(80,width*.19)).pop() || 25;
    const length = Math.round(distance/groundMetresPerPx);
    q('.scale-panel span').textContent = distance >= 1000 ? '1 km' : distance + ' m';
    q('.scale-panel svg').setAttribute('width',length + 2);
    q('.scale-panel path').setAttribute('d',`M1 0.5v3h${length}v-3`);
  }
  buildLayers() {
    this.raster = createSvg('image', {class:'raster', x:0, y:0, width:this.data.width,
      height:this.data.height, preserveAspectRatio:'none'});
    const roads = createSvg('g', {fill:'none','stroke-linejoin':'round','stroke-linecap':'round'});
    const roadPath = this.data.roads.map(road => pathFrom(road.points)).join('');
    roads.append(createSvg('path',{class:'road-case',d:roadPath,'vector-effect':'non-scaling-stroke'}),
      createSvg('path',{class:'road',d:roadPath,'vector-effect':'non-scaling-stroke'}));

    this.roadLabels = createSvg('g', {class:'road-labels','font-family':'system-ui,sans-serif',
      'font-weight':500,'text-anchor':'middle','paint-order':'stroke','stroke-linejoin':'round'});
    roadLabels.forEach(([name, x, y, angle], index) => {
      this.roadLabels.append(textNode(name, {transform:`translate(${x} ${y}) rotate(${angle})`,
        'data-min':index < 7 ? 0 : 1, dy:'-.35em'}));
    });

    this.zoneLayer = createSvg('g');
    this.corners = createSvg('path', {class:'zone-corners',fill:'none','stroke-width':2,
      'vector-effect':'non-scaling-stroke'});
    this.zoneCaption = textNode('MESA ZONE', {class:'zone-name','font-family':'system-ui,sans-serif',
      'font-weight':700,'paint-order':'stroke'});
    this.zoneLayer.append(createSvg('path', {class:'zone-boundary',d:pathFrom(this.data.zone,true),
      'stroke-dasharray':'4 4','stroke-width':1.25,'vector-effect':'non-scaling-stroke'}),this.corners,this.zoneCaption);

    this.perimeterLayer = createSvg('g');
    this.pin = createSvg('g', {class:'fire-label'});
    this.pin.append(createSvg('path',{d:'M-2 0 -17 -16 H-30',fill:'none','stroke-width':1.2}),
      createSvg('rect',{x:-87,y:-29,width:59,height:23,rx:3,'stroke-width':1}),
      textNode('MESA',{x:-57.5,y:-13,'text-anchor':'middle','font-family':'system-ui,sans-serif',
        'font-weight':700,'font-size':10.5,'letter-spacing':1}));
    this.perimeterLayer.append(createSvg('path',{class:'fire-boundary',d:pathFrom(this.data.perimeter,true),
      'stroke-width':1.9,'vector-effect':'non-scaling-stroke'}),this.pin);
    this.svg.replaceChildren(this.raster,roads,this.roadLabels,this.zoneLayer,this.perimeterLayer);
  }
}
if (!customElements.get('lineholt-fire-map')) customElements.define('lineholt-fire-map', LineholtFireMap);
