"use strict";
const byId = id => document.getElementById(id);
const list = byId("list");
const detail = byId("detail");
const filter = byId("filter");
let groups = [];
let summary = "";
let request = 0;

function append(parent, tag, text) {
  const node = document.createElement(tag);
  node.textContent = text;
  parent.append(node);
  return node;
}

const suggestions = {
  "cognitive-complexity": "Test each outcome before simplifying nested decisions. Try an early return for an invalid input.",
  "cyclomatic-complexity": "Check which branches have tests and whether several handle the same case.",
  "function-lines": "Look for a separate responsibility with a clear input and output.",
  nesting: "Check whether a guard clause would make the normal path clearer.",
  parameters: "Look at the callers. Which values always travel together?",
  duplication: "Compare the copies. Would a change to one also belong in the others?",
  "missing-method": "Check the receiver, inheritance and dynamic dispatch.",
  "laravel-action": "Trace the registered action to the controller and check inherited methods."
};

function select(button, group) {
  list.querySelector('[aria-pressed=true]')?.setAttribute("aria-pressed", "false");
  button.setAttribute("aria-pressed", "true");
  detail.replaceChildren();
  append(detail, "h2", group.location);
  for (const item of group.items) {
    const rule = item.rule || item.kind.replaceAll("_", "-");
    const score = item.rule ? " · " + item.score + " / " + item.limit : "";
    append(detail, "h3", rule + score);
    append(detail, "p", Object.hasOwn(suggestions, rule) ? suggestions[rule] :
      "Check templates, hooks and indirect callers before considering removal.");
    for (const evidence of item.evidence || []) {
      const row = evidence.type === "decision"
        ? "Line " + evidence.line + "   " + evidence.kind + "  +" + evidence.points + "   (nesting " + evidence.nesting + ")"
        : JSON.stringify(evidence);
      append(detail, "pre", row);
    }
    if (!item.rule) append(detail, "pre", JSON.stringify(item, null, 2));
    append(detail, "code", "briarpatch explain " + rule);
  }
  detail.scrollTop = 0;
}

function render() {
  const term = filter.value.trim().toLowerCase();
  list.replaceChildren();
  detail.replaceChildren();
  for (const group of groups) {
    if (!group.search.includes(term)) continue;
    const button = append(list, "button", group.title);
    append(button, "small", group.location);
    button.setAttribute("aria-pressed", "false");
    button.onclick = () => select(button, group);
  }
  byId("stats").textContent = summary + list.childElementCount + " of " + groups.length + " groups";
  list.scrollTop = 0;
  if (list.firstChild) list.firstChild.click();
  else append(detail, "p", groups.length ? "No matches. Try a different filter." : "No ranked findings. Check enabled rules and uncertainty in the original report.");
}

function load(report, name) {
  if (report.kind !== "overview" || report.schema_version !== 1 || report.status !== "complete" ||
      !Array.isArray(report.priorities)) throw new Error();
  if (!Array.isArray(report.findings) || !Array.isArray(report.review?.findings) ||
      !Number.isInteger(report.parsed)) throw new Error();
  const indexed = new Set();
  const next = report.priorities.map((ref, i) => {
    const health = Array.isArray(ref.findings);
    const items = (health ? ref.findings : [ref.review]).map(index => {
      const key = (health ? "health" : "review") + index;
      if (!Number.isInteger(index) || indexed.has(key)) throw new Error();
      indexed.add(key);
      const item = (health ? report.findings : report.review.findings)[index];
      if (typeof item?.path !== "string" || !Number.isInteger(item.line) ||
          (health ? typeof item.rule !== "string" || !Array.isArray(item.evidence)
                  : typeof item.kind !== "string")) throw new Error();
      return item;
    });
    const first = items[0];
    let primary = first;
    if (ref.primary_copy !== undefined) {
      if (first.rule !== "duplication" || !Number.isInteger(ref.primary_copy)) throw new Error();
      primary = first.evidence[ref.primary_copy];
      if (primary?.type !== "copy" || typeof primary.path !== "string" ||
          !Number.isInteger(primary.line)) throw new Error();
    }
    const label = {test: "tests/fixtures", generated: "generated", composer: "Composer", route_registration: "route registration", migration: "migration"};
    const suffix = Object.hasOwn(label, ref.source) ? " · " + label[ref.source] : "";
    const location = primary.path + ":" + primary.line + suffix;
    const symbol = first.symbol || (first.class ? first.class + "::" : "") + first.name;
    const title = (i + 1) + ". " + (first.rule === "duplication" ? "Duplicate code" : symbol);
    const search = [location, title, first.path + ":" + first.line, ...items.flatMap(f => [(f.rule || f.kind).replaceAll("_", "-"),
      ...(f.evidence || []).map(e => e.path)])].join(" ").toLowerCase();
    return {items, title, location, search};
  });
  if (indexed.size !== report.findings.length + report.review.findings.length) throw new Error();
  const exclusions = report.settings?.exclude ?? [];
  const matches = report.review.excluded ?? [];
  const lengthPaths = report.settings?.exclude_from_function_lines ?? [];
  const duplicatePaths = report.settings?.exclude_from_duplication ?? [];
  if (![exclusions, matches, lengthPaths, duplicatePaths].every(paths => Array.isArray(paths) &&
      paths.every(path => typeof path === "string"))) throw new Error();
  const scope = byId("scope");
  const notes = [];
  const coverage = report.review.coverage;
  if (coverage == null) {
    notes.push("Unused-code coverage unavailable in this report.");
  } else {
    const sum = (...values) => {
      if (!values.every(n => Number.isSafeInteger(n) && n >= 0)) throw new Error();
      const result = values.reduce((a, b) => a + b, 0);
      if (!Number.isSafeInteger(result)) throw new Error();
      return result;
    };
    const total = counts => sum(counts.referenced, counts.uncertain, counts.candidates);
    const u = coverage.unreviewed;
    const functions = total(coverage.functions);
    const methods = total(coverage.private_methods);
    const outside = sum(u.public_methods, u.protected_methods, u.private_methods, u.methods_without_body);
    const types = sum(u.classes, u.traits, u.interfaces, u.enums);
    notes.push("Unused-code review · named functions " + functions + " · private methods " + methods);
    if (types || outside) notes.push("Outside review · types " + types + " · methods " + outside);
  }
  if (exclusions.length || matches.length) {
    notes.push("Exclusions (" + matches.length + " matched) · " +
      (exclusions.length ? exclusions : matches).join(", ") +
      ". Check excluded files for callers and declarations.");
  }
  if (lengthPaths.length) notes.push("Skip function-lines in " + lengthPaths.join(", "));
  if (duplicatePaths.length) notes.push("Skip duplication in " + duplicatePaths.join(", "));
  scope.hidden = !notes.length;
  scope.textContent = notes.join(" · ");
  groups = next;
  summary = name + " · " + report.parsed + " PHP files · " + report.configuration + " limits · ";
  filter.value = "";
  byId("error").textContent = "";
  render();
}

filter.oninput = render;
byId("sample").onclick = () => {
  request++;
  load(JSON.parse(byId("sample").dataset.report), "Sample");
};
byId("file").onchange = async event => {
  const file = event.target.files[0];
  if (!file) return;
  event.target.value = "";
  const id = ++request;
  try {
    const text = await file.text();
    if (id === request) load(JSON.parse(text), file.name);
  } catch {
    if (id === request) byId("error").textContent = "Could not open this file. Choose a complete overview from briarpatch --format json.";
  }
};
byId("sample").click();
