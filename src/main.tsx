import React from "react";
import ReactDOM from "react-dom/client";
import "./styles/fonts";
import "./styles/index.css";
import App from "./App";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { reportUncaughtErrors } from "./lib/reportError";

reportUncaughtErrors();

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <ErrorBoundary fullScreen>
      <App />
    </ErrorBoundary>
  </React.StrictMode>,
);
