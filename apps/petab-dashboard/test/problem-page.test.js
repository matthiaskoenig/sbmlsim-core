// @vitest-environment jsdom
// The page of an open problem as a reader sees it: its overview (the README, the counts of its
// tables and the size of its model, its license and source) above its tables, and one search
// which, once the typing paused, keeps the passages and the rows which hold its words, counts
// them, marks them, and gives everything back when it is cleared.

import { createApp, h, nextTick } from "vue";
import { afterEach, describe, expect, it, vi } from "vitest";

import ProblemPage from "../src/components/ProblemPage.vue";
import { createStore } from "../src/store.js";
import { BOEHM, fakeEngine } from "./helpers.js";

window.HTMLElement.prototype.scrollIntoView = () => {};

async function mount(open = (store) => store.openExample(BOEHM)) {
  const store = createStore({ engine: fakeEngine() });
  expect(await open(store)).toBe(true);
  const element = document.createElement("div");
  document.body.append(element);
  const app = createApp({ provide: { store }, render: () => h(ProblemPage) });
  app.mount(element);
  await nextTick();
  return { element, store, app };
}

const stat = (element, label) => [...element.querySelectorAll(".stat")].find((node) => node.querySelector("dt").textContent === label)?.querySelector("dd").firstChild.textContent;

async function type(element, text) {
  const input = element.querySelector("input[type=search]");
  input.value = text;
  input.dispatchEvent(new Event("input"));
  await nextTick();
  vi.advanceTimersByTime(200);
  await nextTick();
  await nextTick();
}

describe("the page of a problem", () => {
  afterEach(() => {
    vi.useRealTimers();
    document.body.innerHTML = "";
  });

  it("shows the overview of an example: its README, counts, model, license and source", async () => {
    const { element, app } = await mount();
    expect(element.querySelector("h1").textContent).toBe("Boehm 2014, STAT5 dimerization");
    expect(element.querySelector(".byline").textContent).toMatch(/Boehm et al\., J\. Proteome Res\./);
    // the README without its title, which the page has
    expect(element.querySelector(".markdown h2")).toBeNull();
    expect(element.querySelector(".about").textContent).toMatch(/formulas over several species/);
    expect(stat(element, "Observables")).toBe("3");
    expect(stat(element, "Measurements")).toBe("48");
    expect(stat(element, "Estimated")).toBe("1");
    expect(stat(element, "Fixed")).toBe("2");
    expect([...element.querySelectorAll(".sizes li")].map((li) => li.textContent)).toEqual(["8 species", "9 reactions", "2 compartments", "15 parameters", "0 events"]);
    const meta = element.querySelector(".meta").textContent;
    expect(meta).toMatch(/BSD-3-Clause/);
    expect(meta).toMatch(/examples\/Boehm_JProteomeRes2014/);
    expect(element.querySelectorAll(".table-tab").length).toBeGreaterThanOrEqual(3);
    app.unmount();
  });

  it("filters the overview and the tables by a search, and restores them when it is cleared", async () => {
    vi.useFakeTimers();
    const { element, app } = await mount();
    const rows = () => element.querySelectorAll(".explorer tbody tr").length;
    expect(rows()).toBe(48);

    await type(element, "pSTAT5A_rel");
    expect(rows()).toBe(16);
    expect(element.querySelector(".search-summary").textContent).toMatch(/^\s*18 rows in 3 tables/);
    expect(element.querySelectorAll(".explorer tbody mark").length).toBeGreaterThan(0);

    await type(element, "STAT5A observables");
    // a passage of the README which holds both words, marked
    expect(element.querySelector(".search-summary").textContent).toMatch(/passages? of the overview/);
    expect([...element.querySelectorAll(".about mark")].map((mark) => mark.textContent.toLowerCase())).toContain("observables");

    await type(element, "no such thing anywhere");
    expect(element.querySelector(".search-summary").textContent.trim()).toBe("Nothing matches “no such thing anywhere”.");
    expect(element.querySelector(".about").textContent).toMatch(/No passage of the overview matches/);

    element.querySelector("button.clear").click();
    await nextTick();
    await nextTick();
    expect(rows()).toBe(48);
    expect(element.querySelectorAll("mark").length).toBe(0);
    expect(element.querySelector(".about").textContent).toMatch(/formulas over several species/);
    app.unmount();
  });

  it("does not search before the typing paused", async () => {
    vi.useFakeTimers();
    const { element, app } = await mount();
    const input = element.querySelector("input[type=search]");
    input.value = "pSTAT5B_rel";
    input.dispatchEvent(new Event("input"));
    await nextTick();
    vi.advanceTimersByTime(100);
    await nextTick();
    expect(element.querySelectorAll(".explorer tbody tr").length).toBe(48);
    vi.advanceTimersByTime(100);
    await nextTick();
    await nextTick();
    expect(element.querySelectorAll(".explorer tbody tr").length).toBe(16);
    app.unmount();
  });

  it("keeps the rows of a table of the README which match, and its header", async () => {
    vi.useFakeTimers();
    const { element, app } = await mount((store) => store.openExample("midazolam_iv_po"));
    const tables = () => [...element.querySelectorAll(".about .md-table")];
    const all = tables().map((table) => table.querySelectorAll("tbody tr").length);
    expect(all).toEqual([5, 16, 11, 8, 1, 27, 6, 6]);
    await type(element, "Allonen1981");
    // the row of the data in the table of the source, the row of the study in the table of the export
    expect(tables().map((table) => table.querySelectorAll("tbody tr").length)).toEqual([1, 1]);
    expect(tables()[1].querySelectorAll("thead th").length).toBeGreaterThan(1);
    expect([...element.querySelectorAll(".about tbody mark")].map((mark) => mark.textContent)).toContain("Allonen1981");
    element.querySelector("button.clear").click();
    await nextTick();
    await nextTick();
    expect(tables().map((table) => table.querySelectorAll("tbody tr").length)).toEqual(all);
    app.unmount();
  });
});
