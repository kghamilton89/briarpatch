const music = document.querySelector(".music");
if (music) {
  const track = document.querySelector("audio");
  music.hidden = false;
  track.volume = 0.35;
  music.onclick = async () => {
    if (track.paused) {
      try {
        if (track.error) track.load();
        await track.play();
      } catch {
        music.title = "Retry music";
        document.querySelector('[role="status"]').textContent = "Could not play music.";
      }
    } else {
      track.pause();
    }
  };
  function updateMusic() {
    music.setAttribute("aria-pressed", String(!track.paused));
    music.title = track.error ? "Retry music" : track.paused ? "Play music" : "Pause music";
  }
  track.onplaying = track.onpause = updateMusic;
  updateMusic();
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
