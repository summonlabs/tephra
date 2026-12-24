import { render } from "solid-js/web";
import { App } from "./App";
import { WEB } from "./bridge";
import { Linking } from "./Linking";
import { follow } from "./Preview";
import "./theme";
import "./style.css";

// A middle or Ctrl click would open a bare window, so every link goes the ordinary way.
for (const kind of ["click", "auxclick"] as const) document.addEventListener(kind, (e) => {
  const link = e.button < 2 && (e.target as Element).closest?.<HTMLAnchorElement>("a[href]");
  if (!link || link.download) return;
  e.preventDefault();
  if (WEB) window.open(link.href, "_blank", "noopener"); else follow(link.href);
});

render(() => (WEB ? <Linking><App /></Linking> : <App />), document.getElementById("root")!);
