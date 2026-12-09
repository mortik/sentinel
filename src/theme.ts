import { getCurrentWindow } from "@tauri-apps/api/window";

export interface Theme {
  id: string;
  name: string;
  description: string;
  dark: boolean;
  swatch: string[];
}

export const themes: Theme[] = [
  {
    id: "holo",
    name: "Holo HUD",
    description: "Cyan glow, grid and scanlines",
    dark: true,
    swatch: ["#03060c", "#091422", "#3ee6ff", "#3dffa8", "#ffb547"],
  },
  {
    id: "classic",
    name: "Classic dark",
    description: "Flat, quiet dashboard",
    dark: true,
    swatch: ["#0d1117", "#161b22", "#4493f8", "#3fb950", "#d29922"],
  },
  {
    id: "daylight",
    name: "Daylight",
    description: "Bright cards, each in its own colour",
    dark: false,
    swatch: ["#eef6f8", "#ffffff", "#0e93ad", "#d93a74", "#d98a00"],
  },
  {
    id: "solarized-light",
    name: "Solarized light",
    description: "Warm paper tones",
    dark: false,
    swatch: ["#eee8d5", "#fdf6e3", "#268bd2", "#859900", "#b58900"],
  },
];

const STORAGE_KEY = "sentinel-theme";

/** Applies a theme to the page and the native window chrome. */
export function applyTheme(id: string) {
  const theme = themes.find((t) => t.id === id) ?? themes[0];
  document.documentElement.dataset.theme = theme.id;
  localStorage.setItem(STORAGE_KEY, theme.id);
  getCurrentWindow()
    .setTheme(theme.dark ? "dark" : "light")
    .catch(() => {});
}

/** The last applied theme, so the first paint matches before config loads. */
export function storedTheme(): string {
  return localStorage.getItem(STORAGE_KEY) ?? themes[0].id;
}
