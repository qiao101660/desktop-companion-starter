import { createApp } from "vue";
import App from "./App.vue";
import "./style.css";

// Model assets are static files under public/models (npm run assets:sync). Vite does
// not hot-reload them, so a full page reload is what picks up a rebuilt GLB/VRM.
createApp(App).mount("#app");
