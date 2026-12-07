import { createApp } from "vue";
import App from "./App.vue";
import "./style.css";
import { applyTheme, storedTheme } from "./theme";
import { trackWatchedGreen } from "./greenWatch";

applyTheme(storedTheme());
trackWatchedGreen();

createApp(App).mount("#app");
