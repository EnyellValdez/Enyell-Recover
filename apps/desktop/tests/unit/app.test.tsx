import { describe, expect, it } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import App from "../../src/App";

describe("app shell without the engine", () => {
  it("renders the dashboard and tells the user no engine is connected", () => {
    render(<App lang="en" />);
    expect(screen.getByRole("heading", { name: "Get your files back" })).toBeInTheDocument();
    expect(screen.getAllByText(/runs inside the ENYELL RECOVER desktop app/).length).toBeGreaterThan(0);
  });
  it("navigates to every page from the sidebar", () => {
    render(<App lang="en" />);
    const nav = within(screen.getByRole("navigation", { name: "Main" }));
    const buttons = nav.getAllByRole("button").filter((b) => !b.textContent?.includes("Restart"));
    expect(buttons.length).toBe(17);
    for (const b of buttons) {
      fireEvent.click(b);
      expect(b).toHaveAttribute("aria-current", "page");
    }
    expect(screen.getByText("ENYELL STUDIOS", { selector: "dd" })).toBeInTheDocument();
    expect(screen.getByText("Enyell Valdez", { selector: "dd" })).toBeInTheDocument();
  });
  it("shows Spanish", () => {
    render(<App lang="es" />);
    expect(screen.getByRole("heading", { name: "Recupera tus archivos" })).toBeInTheDocument();
  });
});
