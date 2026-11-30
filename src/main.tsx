// main.tsx
// Ponto de entrada da aplicação React do JGP Meeting.

import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { ComplianceOverlay } from "./components/ComplianceOverlay";
import { MeetingPrompt } from "./components/MeetingPrompt";
import "./index.css";

const hash = window.location.hash;

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {hash === "#compliance" ? <ComplianceOverlay /> : hash === "#meeting-prompt" ? <MeetingPrompt /> : <App />}
  </React.StrictMode>
);
