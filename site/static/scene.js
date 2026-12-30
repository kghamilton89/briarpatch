const rabbit = document.querySelector(".rabbit");
const brambles = document.querySelector(".brambles");
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");

// The first seven frames are seated poses, then five side and four rear hop frames.
const seated = [
  [0, 0], [1200, 1], [1320, 0],
  [2300, 2], [2510, 3], [2900, 4], [3040, 3], [3180, 4], [3320, 3],
  [4080, 5], [4210, 6], [4350, 5], [4480, 6], [4720, 2], [5080, 0],
  [5650, 7],
];

// Landing points in the valley artwork, measured at the rabbit's feet.
const home = [1345, 800, 1];
const trail = [
  home, [1170, 853, .91], [994, 890, .78], [862, 914, .68],
  [902, 882, .51], [948, 866, .34], [965, 912, .23],
];
const returning = [[1554, 784, .78], [1456, 780, .9], home];
const hopMs = 300;
const departure = 5900;
const outOfSight = departure + (trail.length - 1) * hopMs;
const reappear = outOfSight + 3100;
const settled = reappear + (returning.length - 1) * hopMs;
const cycle = 15000;

function pose(frame) {
  rabbit.style.setProperty("--pose", frame * 100 / 15 + "%");
}

function hop(route, progress) {
  const index = Math.floor(progress);
  const t = progress - index;
  const [x, y, scale] = route[index].map((start, i) =>
    start + (route[index + 1][i] - start) * t
  );
  const arc = 4 * t * (1 - t);
  const away = route === trail && index >= 3;
  pose(away ? 12 + Math.floor(t * 4) : 7 + Math.floor(t * 5));
  rabbit.style.left = x / 1672 * 100 + "%";
  rabbit.style.top = y / 941 * 100 + "%";
  rabbit.style.setProperty("--scale", scale);
  rabbit.style.setProperty("--lift", -arc * 25 + "%");
  rabbit.style.setProperty("--shadow", 1 - arc * .8);

  // Disappear behind the far lip of the path on the last bound.
  if (away && index === trail.length - 2) {
    rabbit.style.clipPath = `inset(-25% 0 ${t * 110}% 0)`;
  } else {
    rabbit.style.clipPath = "";
  }
}

// Return the time of the next change so the idle pauses require no animation loop.
function scene(ms) {
  rabbit.hidden = ms >= outOfSight && ms < reappear;
  const rustling = ms >= reappear - 400 && ms < settled - 200;
  const bushFrame = Math.floor(ms / 120) % 2 ? "50%" : "100%";
  brambles.style.backgroundPositionX = rustling ? bushFrame : "0%";

  if (ms < departure || ms >= settled) {
    rabbit.removeAttribute("style");
    if (ms >= settled) return cycle;
    const current = seated.findLastIndex(([start]) => ms >= start);
    pose(seated[current][1]);
    return seated[current + 1]?.[0] ?? departure;
  }
  if (ms < outOfSight) {
    hop(trail, (ms - departure) / hopMs);
  } else if (ms < reappear - 400) {
    return reappear - 400;
  } else if (ms >= reappear) {
    hop(returning, (ms - reappear) / hopMs);
  }
  return ms + 40;
}

let timer;
function restart() {
  clearTimeout(timer);
  if (reducedMotion.matches || document.hidden) {
    scene(0);
    return;
  }
  const start = performance.now();
  function tick() {
    const ms = (performance.now() - start) % cycle;
    timer = setTimeout(tick, scene(ms) - ms);
  }
  tick();
}

reducedMotion.addEventListener("change", restart);
document.addEventListener("visibilitychange", restart);
restart();
