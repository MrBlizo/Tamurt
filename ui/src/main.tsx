import ReactDOM from "react-dom/client";
import App from "./App";
import OwnWindow from "./OwnWindow";
import { AppProvider } from "./store";
import "./styles.css";
import "./phone.css";

// emails and drafts can have windows of their own (src/own_windows.rs)
const own = new URLSearchParams(window.location.search).has("own");

ReactDOM.createRoot(document.getElementById("root")!).render(
  <AppProvider own={own}>
    {own ? <OwnWindow /> : <App />}
  </AppProvider>
);
