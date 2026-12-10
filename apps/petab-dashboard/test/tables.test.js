// @vitest-environment jsdom
// The explorer of the tables as a reader uses it: an id in a cell goes to its definition, the id
// in its defining cell lists its uses, back and forward retrace the way, a filter keeps the rows
// with a text and a header sorts by its column.

import { createApp, h, nextTick, reactive } from "vue";
import { describe, expect, it } from "vitest";

import TablesView from "../src/components/TablesView.vue";
import { buildIndex } from "../src/core/links.js";
import { exampleTables } from "./helpers.js";

window.HTMLElement.prototype.scrollIntoView = () => {};

function mount() {
  const index = buildIndex(exampleTables("Boehm_JProteomeRes2014"), new Map([["STAT5A", { kind: "species", name: "" }]]));
  const state = reactive({ problem: { index } });
  const element = document.createElement("div");
  document.body.append(element);
  createApp({ provide: { store: { state } }, render: () => h(TablesView) }).mount(element);
  return element;
}

const click = async (element) => {
  element.click();
  await nextTick();
  await nextTick();
};
const selected = (element) => element.querySelector(".table-tab[aria-selected=true]")?.textContent.replace(/\d+$/, "");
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

  it("filters the rows by a text and sorts them by a column", async () => {
    const element = mount();
    const input = element.querySelector("input[type=search]");
    input.value = "pSTAT5B_rel";
    input.dispatchEvent(new Event("input"));
    await nextTick();
    expect(element.querySelectorAll("tbody tr").length).toBe(16);
    input.value = "nothing such";
    input.dispatchEvent(new Event("input"));
    await nextTick();
    expect(element.querySelector(".no-rows").textContent).toMatch(/No row contains/);
    input.value = "";
    input.dispatchEvent(new Event("input"));
    await nextTick();
    const time = [...element.querySelectorAll("th")].find((th) => th.textContent.includes("time"));
    await click(time.querySelector("button"));
    await click(time.querySelector("button"));
    expect(time.getAttribute("aria-sort")).toBe("descending");
    const first = element.querySelector("tbody tr td:nth-child(4)").textContent;
    expect(Number(first)).toBe(240);
  });
});
