const PERIOD = 250;
const REPEAT = 1000;
const MAX_CHARS = 500;

let last = "";
let sent = 0;



function shown() {
  const video = document.querySelector("#movie_player video");
  if (location.pathname !== "/watch" || !video || video.paused) return "";
  const parts = document.querySelectorAll("#movie_player .ytp-caption-segment");
  const text = Array.from(parts, (part) => part.textContent).join(" ");
  return Array.from(text).slice(0, MAX_CHARS).join("");
}



const timer = setInterval(() => {
  if (!chrome.runtime?.id) {
    clearInterval(timer);
    return;
  }
  const text = shown();
  const now = Date.now();
  if (text === last && (text === "" || now - sent < REPEAT)) return;
  last = text;
  sent = now;
  chrome.runtime.sendMessage({ text }).catch(() => {});
}, PERIOD);
