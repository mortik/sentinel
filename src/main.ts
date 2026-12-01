import { createApp } from "vue";
import App from "./App.vue";
import "./style.css";
import { applyTheme, storedTheme } from "./theme";

applyTheme(storedTheme());

createApp(App).mount("#app");
