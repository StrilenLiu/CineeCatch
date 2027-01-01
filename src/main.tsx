import React from "react";
import ReactDOM from "react-dom/client";
import { App } from "./App";
import { IS_CINEEDROP } from "./services/tauriBridge";
import "./styles.css";

// Apply product flavor attribute synchronously before first paint so CineeDrop cyan-blue theme never flashes purple
if (typeof document !== "undefined") {
  document.documentElement.dataset.flavor = IS_CINEEDROP
    ? "cineedrop"
    : "cineecatch";
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>
);
