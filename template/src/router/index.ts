import { createRouter, createWebHistory } from "vue-router";
import HomeView from "@/views/HomeView.vue";
import LogView from "@/views/LogView.vue";
import Setting from "@/views/SettingView.vue";

const router = createRouter({
  history: createWebHistory(import.meta.env.BASE_URL),
  routes: [
    { path: "/", name: "home", component: HomeView },
    { path: "/log", name: "log", component: LogView },
    { path: "/setting", name: "setting", component: Setting },
  ],
});

export default router;
