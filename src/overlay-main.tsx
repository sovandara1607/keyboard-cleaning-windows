import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { CleaningOverlay } from "./components/CleaningOverlay";
import "./styles.css";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <CleaningOverlay />
  </StrictMode>
);
