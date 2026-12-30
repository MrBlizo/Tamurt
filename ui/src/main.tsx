import ReactDOM from "react-dom/client";
import App from "./App";
import OwnWindow from "./OwnWindow";
import { AppProvider } from "./store";
import "./styles.css";
import "./phone.css";

// emails and drafts can have windows of their own (src/own_windows.rs)
const own = new URLSearchParams(window.location.search).has("own");

// a file that is dropped where nothing takes it would open in place of Tamurt; and an email's
// text is a page of its own, which would swallow whatever is dragged across it
const files = (e: DragEvent) => !!e.dataTransfer?.types.includes("Files");
const dragging = (on: boolean) => document.documentElement.classList.toggle("dragging", on);
window.addEventListener("dragenter", () => dragging(true));
window.addEventListener("dragover", (e) => { if (files(e) && !e.defaultPrevented) { e.preventDefault(); e.dataTransfer!.dropEffect = "none"; } });
window.addEventListener("drop", (e) => { dragging(false); if (files(e)) e.preventDefault(); });
window.addEventListener("dragend", () => dragging(false));
window.addEventListener("dragleave", (e) => { if (!e.relatedTarget) dragging(false); });

ReactDOM.createRoot(document.getElementById("root")!).render(
  <AppProvider own={own}>
    {own ? <OwnWindow /> : <App />}
  </AppProvider>
);
