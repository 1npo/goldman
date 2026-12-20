// Zooming a timeline chart in time and in dollars. A view window `{x, y}` says what is
// shown: `x` is [first, last] in days since 1970 and `y` [low, high] in dollars; null
// means fit: all the days, and the dollars of the points in view. The wheel zooms the
// days around the pointer (with Shift, the dollars), a drag pans, and a drag along an
// axis selects a span of it. Every gesture is a method too, for buttons and keys.

const MIN_DAYS = 3;
const MIN_DOLLARS = 5;

/** How far one press of a zoom button goes: the share of the span that stays. */
const STEP = 0.6;

/** How far the pointer moves (px) along an axis before it selects. */
const SELECT_START = 5;

/** Room above and below the line, as a share of its height. */
const PAD = 0.08;

const clamp = (v, low, high) => Math.min(Math.max(v, low), high);

/** `[low, high]` made at least `least` long (about its middle) and moved inside `[min, max]`. */
export function within([low, high], [min, max], least) {
  const span = clamp(high - low, Math.min(least, max - min), max - min);
  const start = clamp((low + high - span) / 2, min, max - span);
  return [start, start + span];
}

/** `[low, high]` scaled by `factor` with `at` staying where it is, inside `limits`. */
export function zoomed([low, high], factor, at, limits, least) {
  const room = limits[1] - limits[0];
  const span = clamp((high - low) * factor, Math.min(least, room), room);
  const start = at - ((at - low) / (high - low || 1)) * span;
  return within([start, start + span], limits, least);
}

/** The values of the line through `points` ([{x, y}] by x) from day `from` to day `to`. */
function valuesIn(points, [from, to]) {
  const values = points.filter((p) => p.x >= from && p.x <= to).map((p) => p.y);
  // Where the line crosses the edges of the window, between two points.
  for (const x of [from, to]) {
    const i = points.findIndex((p) => p.x > x);
    if (i <= 0) continue;
    const [a, b] = [points[i - 1], points[i]];
    values.push(a.y + ((b.y - a.y) * (x - a.x)) / (b.x - a.x));
  }
  return values;
}

/** The dollars that show `values` with some room around them. */
function fit(values) {
  const low = Math.min(...values);
  const high = Math.max(...values);
  const span = Math.max((high - low) * (1 + 2 * PAD), MIN_DOLLARS);
  const middle = (low + high) / 2;
  return [middle - span / 2, middle + span / 2];
}

export class ChartZoom {
  /** `changed()` hears every change of the view made through this object. */
  constructor({ changed = () => {} } = {}) {
    this.changed = changed;
    this.points = [];
    this.view = { x: null, y: null };
    this.canvas = null;
    this.options = null;
  }

  /** New points ([{x, y}] by x, at least two); the view stays as far as they allow. */
  setPoints(points) {
    this.points = points;
    const { x, y } = this.view;
    this.view = { x: x && this.days(x), y: y && within(y, this.limitsY, MIN_DOLLARS) };
  }

  get limitsX() {
    return [this.points[0].x, this.points.at(-1).x];
  }

  get limitsY() {
    return fit(this.points.map((p) => p.y));
  }

  /** The days shown. */
  get x() {
    return this.view.x ?? this.limitsX;
  }

  /** The dollars shown. */
  get y() {
    return this.view.y ?? within(fit(valuesIn(this.points, this.x)), this.limitsY, MIN_DOLLARS);
  }

  /** How many points are in view. */
  inView() {
    const [from, to] = this.x;
    return this.points.filter((p) => p.x >= from && p.x <= to).length;
  }

  /** A window of days inside the data, or null when it is all of them. */
  days(window) {
    const limits = this.limitsX;
    const [from, to] = within(window, limits, MIN_DAYS);
    return to - from >= limits[1] - limits[0] - 1e-6 ? null : [from, to];
  }

  /** What zooming would change: the buttons that do nothing are disabled. */
  can() {
    const span = ([a, b]) => b - a;
    const more = (a, b) => a > b * (1 + 1e-6);
    const [x, y] = [this.x, this.y];
    return {
      timeIn: more(span(x), Math.min(MIN_DAYS, span(this.limitsX))),
      timeOut: this.view.x !== null,
      earlier: more(x[0] - this.limitsX[0], 0),
      later: more(this.limitsX[1] - x[1], 0),
      dollarsIn: more(span(y), MIN_DOLLARS),
      dollarsOut: more(span(this.limitsY), span(y)),
      fit: this.view.y !== null,
      reset: this.view.x !== null || this.view.y !== null,
    };
  }

  /** Shows the days `x` (null: all), leaving the dollars as they are. */
  showDays(x) {
    this.set({ ...this.view, x: x && this.days(x) });
  }

  /** Zooms the days by `factor` (under 1: in) around day `at`. */
  zoomDays(factor, at = (this.x[0] + this.x[1]) / 2) {
    this.showDays(zoomed(this.x, factor, at, this.limitsX, MIN_DAYS));
  }

  /** Zooms the dollars by `factor` around `at`; they no longer follow the days. */
  zoomDollars(factor, at = (this.y[0] + this.y[1]) / 2) {
    this.set({ ...this.view, y: zoomed(this.y, factor, at, this.limitsY, MIN_DOLLARS) });
  }

  /** Moves the window by shares of its size: `days` later, `dollars` up. */
  pan(days, dollars = 0) {
    const move = ([a, b], by) => [a + (b - a) * by, b + (b - a) * by];
    this.set({
      x: days && this.view.x ? this.days(move(this.view.x, days)) : this.view.x,
      y: dollars ? within(move(this.y, dollars), this.limitsY, MIN_DOLLARS) : this.view.y,
    });
  }

  zoomIn() {
    this.zoomDays(STEP);
  }

  zoomOut() {
    this.zoomDays(1 / STEP);
  }

  dollarsIn() {
    this.zoomDollars(STEP);
  }

  dollarsOut() {
    this.zoomDollars(1 / STEP);
  }

  /** The dollars follow the points in view again. */
  fitDollars() {
    this.set({ ...this.view, y: null });
  }

  /** Everything. */
  reset() {
    this.set({ x: null, y: null });
  }

  set(view) {
    if (JSON.stringify(view) === JSON.stringify(this.view)) return;
    this.view = view;
    this.redraw();
    this.changed();
  }

  /** Puts the view into Chart.js options. */
  apply(options) {
    const { x, y } = options.scales;
    [x.min, x.max] = this.x;
    [y.min, y.max] = this.y;
  }

  redraw() {
    const chart = this.canvas?.chart;
    if (!chart) return;
    this.apply(this.options); // kept for when a change of theme draws the chart anew
    this.apply(chart.options);
    chart.update("none");
  }

  /** Listens on `canvas`, whose chart was made with `options`. */
  attach(canvas, options) {
    this.canvas = canvas;
    this.options = options;
    const box = canvas.parentElement; // the helper's container, as large as the canvas
    box.classList.add("zoomable");
    canvas.tabIndex = 0;
    canvas.addEventListener("keydown", (e) => this.keydown(e));
    box.addEventListener("wheel", (e) => this.wheel(e), { passive: false });
    box.addEventListener("pointerdown", (e) => this.press(e));
    box.addEventListener("pointermove", (e) => {
      if (!this.dragging) box.dataset.over = this.place(e).part;
    });
    // No tooltip follows the pointer while it drags.
    box.addEventListener("mousemove", (e) => {
      if (this.dragging) e.stopPropagation();
    }, { capture: true });
  }

  /** Where the pointer is: which part of the chart, and the day and dollars there. */
  place(event) {
    const { chartArea: area, scales } = this.canvas.chart;
    const box = this.canvas.getBoundingClientRect();
    const px = event.clientX - box.left;
    const py = event.clientY - box.top;
    const part = py > area.bottom ? "days" : px < area.left ? "dollars" : "plot";
    return { px, py, part, day: scales.x.getValueForPixel(px), dollars: scales.y.getValueForPixel(py) };
  }

  /** Left and Right pan the days, Up and Down the dollars. */
  keydown(event) {
    const by = { ArrowLeft: [-0.2, 0], ArrowRight: [0.2, 0], ArrowUp: [0, 0.2], ArrowDown: [0, -0.2] }[event.key];
    if (!by || event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
    event.preventDefault();
    this.pan(...by);
  }

  wheel(event) {
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    const lines = event.deltaMode === WheelEvent.DOM_DELTA_PIXEL ? 1 : 20;
    const before = this.view;
    const at = this.place(event);
    if (!event.shiftKey && Math.abs(event.deltaX) > Math.abs(event.deltaY)) {
      this.pan((event.deltaX * lines) / this.canvas.clientWidth);
    } else {
      // With Shift, some systems turn the wheel sideways.
      const turn = clamp((event.deltaY || event.deltaX) * lines, -200, 200);
      const factor = Math.exp(turn * 0.002);
      const can = this.can();
      if (event.shiftKey) {
        if (turn < 0 ? can.dollarsIn : can.dollarsOut) this.zoomDollars(factor, at.dollars);
      } else if (turn < 0 ? can.timeIn : can.timeOut) this.zoomDays(factor, at.day);
    }
    // At the end of the zoom the wheel scrolls the page, as it does elsewhere.
    if (this.view !== before) event.preventDefault();
  }

  press(event) {
    if (event.button !== 0 || this.dragging) return;
    const box = this.canvas.parentElement;
    const from = this.place(event);
    const start = this.view;
    const [x, y] = [this.x, this.y];
    const { chartArea: area } = this.canvas.chart;
    const listening = new AbortController();
    const { signal } = listening;
    let band = null;
    let span = null;
    this.dragging = true;
    box.dataset.dragging = from.part;
    this.canvas._basecoatChartTooltip?.setAttribute("hidden", "");

    const pan = (px, py) => {
      const days = ((from.px - px) / area.width) * (x[1] - x[0]);
      const dollars = ((py - from.py) / area.height) * (y[1] - y[0]);
      this.set({
        x: start.x && this.days([x[0] + days, x[1] + days]),
        y: start.y && within([y[0] + dollars, y[1] + dollars], this.limitsY, MIN_DOLLARS),
      });
    };
    const select = (px, py) => {
      const days = from.part === "days";
      const [low, high] = days ? [area.left, area.right] : [area.top, area.bottom];
      const ends = [days ? from.px : from.py, days ? px : py].map((v) => clamp(v, low, high)).sort((a, b) => a - b);
      span = ends[1] - ends[0] >= SELECT_START ? ends : null;
      if (!band) {
        band = document.createElement("div");
        band.className = "zoom-band";
        box.append(band);
      }
      band.hidden = !span;
      const [left, top, width, height] = days
        ? [ends[0], area.top, ends[1] - ends[0], area.height]
        : [area.left, ends[0], area.width, ends[1] - ends[0]];
      // The container has padding around the canvas.
      const { offsetLeft, offsetTop } = this.canvas;
      Object.assign(band.style, { left: `${offsetLeft + left}px`, top: `${offsetTop + top}px`, width: `${width}px`, height: `${height}px` });
    };
    const stop = () => {
      listening.abort();
      band?.remove();
      this.dragging = false;
      delete box.dataset.dragging;
    };
    window.addEventListener("pointermove", (e) => {
      if (!this.canvas.chart) {
        stop(); // the view was left or redrawn
        return;
      }
      const { px, py } = this.place(e);
      if (from.part === "plot") pan(px, py);
      else select(px, py);
    }, { signal });
    window.addEventListener("pointerup", () => {
      stop();
      const { scales } = this.canvas.chart ?? {};
      if (!span || !scales) return;
      if (from.part === "days") this.showDays(span.map((v) => scales.x.getValueForPixel(v)));
      else {
        const [high, low] = span.map((v) => scales.y.getValueForPixel(v));
        this.set({ ...this.view, y: within([low, high], this.limitsY, MIN_DOLLARS) });
      }
    }, { signal });
    window.addEventListener("pointercancel", stop, { signal });
    window.addEventListener("keydown", (e) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      stop();
      if (from.part === "plot") this.set(start);
    }, { signal, capture: true });
  }
}
