import { createApp } from "vue";

import App from "./App.vue";
import { followTheme } from "./theme.js";
import "./style.css";

followTheme(document);
createApp(App).mount("#app");
