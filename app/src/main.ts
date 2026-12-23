import { mount } from "svelte";
import App from "./App.svelte";
import { connect } from "./lib/backend";
import { Store } from "./lib/store.svelte";
import "./main.css";

function followTheme(): void {
  const forced = import.meta.env.DEV ? new URLSearchParams(location.search).get("theme") : null;
  const dark = matchMedia("(prefers-color-scheme: dark)");
  const apply = () => {
    document.documentElement.dataset.theme = forced ?? (dark.matches ? "dark" : "light");
  };
  dark.addEventListener("change", apply);
  apply();
}

followTheme();
const store = new Store(await connect());
mount(App, { target: document.getElementById("app") as HTMLElement, props: { store } });
void store.start();
