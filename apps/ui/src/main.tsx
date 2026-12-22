import React from "react";
import ReactDOM from "react-dom/client";
import "@fontsource-variable/inter";
import "@fontsource-variable/plus-jakarta-sans";
import App from "./App";
import { MiniPlayer } from "./components/MiniPlayer";
import "./styles/index.css";

const isMiniMode = new URLSearchParams(window.location.search).get("mode") === "mini";

if (isMiniMode) {
  document.getElementById("boot-splash")?.remove();
}

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    {isMiniMode ? <MiniPlayer /> : <App />}
  </React.StrictMode>
);
