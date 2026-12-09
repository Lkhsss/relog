import { createRouter, createWebHistory } from "vue-router";
import axios from "axios";
import HomeView from "@/views/HomeView.vue";
import LogView from "@/views/LogView.vue";
import LoginView from "@/views/LoginView.vue";
import Setting from "@/views/SettingView.vue";

const router = createRouter({
  history: createWebHistory(import.meta.env.BASE_URL),
  routes: [
    { path: "/login", name: "login", component: LoginView },
    { path: "/", name: "home", component: HomeView },
    { path: "/log", name: "log", component: LogView },
    { path: "/setting", name: "setting", component: Setting },
  ],
});

router.beforeEach(async (to) => {
  if (to.name === "login") return true;

  try {
    await axios.get("/api/auth");
    return true;
  } catch (error) {
    if (axios.isAxiosError(error) && error.response?.status === 401) {
      return { name: "login", query: { redirect: to.fullPath } };
    }
    throw error;
  }
});

export default router;
