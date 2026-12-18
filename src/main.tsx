import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import PetOverlay from "./PetOverlay";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {"__TANUKI_PET__" in window ? <PetOverlay /> : <App />}
  </React.StrictMode>,
);
