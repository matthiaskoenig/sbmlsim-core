// @vitest-environment jsdom
// The tables of a problem as a reader uses them: an id in a cell goes to its definition, the id
// in its defining cell lists its uses, back and forward retrace the way, the search of the page
// keeps the rows it found and marks its words, and a header sorts by its column.

import { createApp, h, nextTick, reactive } from "vue";
import { describe, expect, it } from "vitest";

import ProblemTables from "../src/components/ProblemTables.vue";
import { buildIndex } from "../src/core/links.js";
import { searchIndex, searchTables, terms } from "../src/core/search.js";
import { exampleTables } from "./helpers.js";

window.HTMLElement.prototype.scrollIntoView = () => {};

function mount({ state = reactive({ problem: null }), props = reactive({ words: [], found: null }), onNavigate } = {}) {
  const index = buildIndex(exampleTables("Boehm_JProteomeRes2014"), new Map([["STAT5A", { kind: "species", name: "" }]]));
  state.problem = { index };
  const element = document.createElement("div");
  document.body.append(element);
  createApp({ provide: { store: { state } }, render: () => h(ProblemTables, { ...props, onNavigate }) }).mount(element);
  return element;
}

const click = async (element) => {
  element.click();
  await nextTick();
  await nextTick();
};
const selected = (element) => element.querySelector(".table-tab[aria-pressed=true]")?.firstChild.textContent.trim();
const tab = (element, label) => [...element.querySelectorAll(".table-tab")].find((button) => button.textContent.startsWith(label));
const place = (element) => element.querySelector(".place span")?.textContent;
const linkNamed = (element, text, kind = "") => [...element.querySelectorAll(`a.link${kind}`)].find((a) => a.textContent === text);

describe("the explorer of the tables", () => {
  it("goes from a use to the definition and from the definition to the uses, and back", async () => {
    const element = mount();
    expect(selected(element)).toBe("Measurements");
    expect(element.querySelectorAll("tbody tr").length).toBe(48);

    await click(linkNamed(element, "pSTAT5A_rel"));
    expect(selected(element)).toBe("Observables");
    expect(place(element)).toBe("The observable pSTAT5A_rel");
    expect([...element.querySelectorAll("tr.marked")].map((row) => row.dataset.row)).toEqual(["0"]);

    await click(linkNamed(element, "pSTAT5A_rel", ".uses"));
    expect(place(element)).toBe("Uses of the observable pSTAT5A_rel");
    expect(element.querySelectorAll(".group").length).toBe(1);
    expect(element.querySelectorAll(".group tbody tr").length).toBe(16);

    await click(element.querySelector("[aria-label=Back]"));
    expect(place(element)).toBe("The observable pSTAT5A_rel");
    await click(element.querySelector("[aria-label=Back]"));
    expect(selected(element)).toBe("Measurements");
    expect(element.querySelector("[aria-label=Back]").disabled).toBe(true);
    await click(element.querySelector("[aria-label=Forward]"));
    expect(selected(element)).toBe("Observables");
  });

  it("keeps the rows a search found, counts them on the tabs, marks the words and sorts by a column", async () => {
    const state = reactive({ problem: null });
    const props = reactive({ words: [], found: null });
    const element = mount({ state, props });
    const index = state.problem.index;
    const words = terms("pSTAT5B_rel");
    props.words = words;
    props.found = searchTables(searchIndex(index.tables), words);
    await nextTick();
    await nextTick();
    expect(element.querySelectorAll("tbody tr").length).toBe(16);
    expect(tab(element, "Measurements").querySelector(".count").textContent).toBe("16/48");
    expect(tab(element, "Observables").querySelector(".count").textContent).toBe("1/3");
    expect([...element.querySelectorAll("tbody mark")].every((mark) => mark.textContent.toLowerCase() === "pstat5b_rel")).toBe(true);
    // in its observable, its noise parameter and its dataset
    expect(element.querySelectorAll("tbody mark").length).toBe(48);

    // a search the table shown has no row of goes to the first table which has
    const other = terms("Epo_degradation_BaF3");
    props.words = other;
    props.found = searchTables(searchIndex(index.tables), other);
    await nextTick();
    await nextTick();
    expect(selected(element)).toBe("Parameters");
    expect(tab(element, "Measurements").classList.contains("none")).toBe(true);

    props.words = terms("nothing such");
    props.found = searchTables(searchIndex(index.tables), props.words);
    await nextTick();
    expect(element.querySelector(".no-rows").textContent).toBe("No row of this table matches “nothing such”.");

    props.words = [];
    props.found = null;
    await nextTick();
    await click(tab(element, "Measurements"));
    expect(tab(element, "Measurements").querySelector(".count").textContent).toBe("48");
    const time = [...element.querySelectorAll("th")].find((th) => th.textContent.includes("time"));
    await click(time.querySelector("button"));
    await click(time.querySelector("button"));
    expect(time.getAttribute("aria-sort")).toBe("descending");
    const first = element.querySelector("tbody tr td:nth-child(4)").textContent;
    expect(Number(first)).toBe(240);
  });

  it("leaves the search where a link is followed", async () => {
    const state = reactive({ problem: null });
    const props = reactive({ words: terms("pSTAT5A_rel"), found: null });
    const navigated = [];
    const element = mount({ state, props, onNavigate: () => navigated.push(true) });
    props.found = searchTables(searchIndex(state.problem.index.tables), props.words);
    await nextTick();
    await click(linkNamed(element, "pSTAT5A_rel"));
    expect(navigated).toHaveLength(1);
  });
});
