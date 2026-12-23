import { render } from "solid-js/web";
import { App } from "./App";
import { follow } from "./Preview";
import "./theme";
import "./style.css";

// A middle or Ctrl click would open a bare window, so every link goes the ordinary way.
for (const kind of ["click", "auxclick"] as const) document.addEventListener(kind, (e) => {
  const link = e.button < 2 && (e.target as Element).closest?.<HTMLAnchorElement>("a[href]");
  if (link) { e.preventDefault(); follow(link.href); }
});

render(() => <App />, document.getElementById("root")!);
