import { createApp } from "vue";
import App from "./App.vue";
import "./style.css";
import { applyTheme, storedTheme } from "./theme";
import { trackWatchedGreen } from "./greenWatch";

applyTheme(storedTheme());
trackWatchedGreen();

// Each button click sends out a short ring (see .zap in style.css).
document.addEventListener("pointerdown", (e) => {
  const button = (e.target as Element | null)?.closest?.("button");
  if (!button || button.disabled) return;
  button.classList.remove("zap");
  void button.offsetWidth;
  button.classList.add("zap");
  button.addEventListener("animationend", () => button.classList.remove("zap"), { once: true });
});

createApp(App).mount("#app");
