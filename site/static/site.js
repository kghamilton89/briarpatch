const music = document.querySelector(".music");
if (music && window.AudioContext) {
  let context;
  music.hidden = false;
  music.title = "Play music";

  // Decode once. The audio thread loops the samples without restarting a media element.
  async function startLoop() {
    context = new AudioContext();
    await context.resume();
    const response = await fetch(music.dataset.track);
    if (!response.ok) throw new Error("Music unavailable");
    const source = context.createBufferSource();
    source.buffer = await context.decodeAudioData(await response.arrayBuffer());
    source.loop = true;
    const gain = context.createGain();
    gain.gain.value = 0.35;
    source.connect(gain).connect(context.destination);
    source.start();
  }

  music.onclick = async () => {
    if (music.hasAttribute("aria-busy")) return;
    music.setAttribute("aria-busy", "true");
    try {
      if (!context) await startLoop();
      else if (context.state === "running") await context.suspend();
      else await context.resume();
      const playing = context.state === "running";
      music.setAttribute("aria-pressed", String(playing));
      music.title = playing ? "Pause music" : "Play music";
    } catch {
      context?.close();
      context = null;
      music.setAttribute("aria-pressed", "false");
      music.title = "Retry music";
      document.querySelector('[role="status"]').textContent = "Could not play music.";
    } finally {
      music.removeAttribute("aria-busy");
    }
  };
}

const menu = document.querySelector(".menu");
if (menu) {
  menu.hidden = false;
  menu.onclick = () => {
    const open = document.querySelector("#guides").classList.toggle("open");
    menu.setAttribute("aria-expanded", String(open));
  };
  document.querySelectorAll(".jump a").forEach(link => {
    link.onclick = () => { link.closest("details").open = false; };
  });
  document.querySelectorAll("table").forEach(table => {
    const wrap = document.createElement("div");
    wrap.className = "table";
    table.replaceWith(wrap);
    wrap.append(table);
  });
}

function copyButton(code) {
  const button = document.createElement("button");
  button.className = "copy";
  const label = code.closest(".install") ? "Copy Homebrew command" : "Copy code";
  button.setAttribute("aria-label", label);
  button.title = label;
  let timeout;
  button.onclick = async () => {
    clearTimeout(timeout);
    try {
      await navigator.clipboard.writeText(code.textContent.trimEnd());
      button.dataset.feedback = "Copied";
    } catch {
      const selection = window.getSelection();
      selection.selectAllChildren(code);
      button.dataset.feedback = "Select and copy";
    }
    const status = document.querySelector('[role="status"]');
    status.textContent = button.dataset.feedback;
    timeout = setTimeout(() => {
      delete button.dataset.feedback;
      status.textContent = "";
    }, 1900);
  };
  return button;
}

document.querySelectorAll(".install, pre").forEach(block => {
  const code = block.querySelector("code");
  if (code) block.append(copyButton(code));
});
