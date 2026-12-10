import React from "react";
import ReactDOM from "react-dom/client";
import "@fontsource-variable/geist";
import "@fontsource-variable/geist-mono";
import "./styles.css";
import App from "./App";
import { LogWindow } from "./components/LogWindow";

// the launcher, or a game's log window opened on a second screen (?log=<instance>)
const log = new URLSearchParams(location.search).get("log");

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>{log ? <LogWindow id={log} /> : <App />}</React.StrictMode>,
);
