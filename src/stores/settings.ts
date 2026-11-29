import { defineStore } from "pinia";
import { ref } from "vue";
import { api, type AppSettings } from "../api";

const DEFAULTS: AppSettings = {
  svn_path: null,
  vscode_path: null,
  scan_depth: 3,
  auto_refresh_secs: 0,
  auto_check_update: true,
  auto_update_interval_mins: 0,
};

export const useSettingsStore = defineStore("settings", () => {
  const settings = ref<AppSettings>({ ...DEFAULTS });
  const loaded = ref(false);

  async function load() {
    settings.value = { ...DEFAULTS, ...(await api.loadSettings()) };
    loaded.value = true;
  }

  async function save(next: AppSettings) {
    settings.value = next;
    await api.saveSettings(next);
  }

  return { settings, loaded, load, save };
});
