"use strict";
const byId = id => document.getElementById(id);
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

function checkFinding(item) {
  if (typeof item?.path !== "string" || !Number.isInteger(item.line) ||
      typeof item.rule !== "string" || !item.rule || !Array.isArray(item.evidence)) throw new Error();
  for (const e of item.evidence) {
    if (typeof e.type !== "string") throw new Error();
    if (item.rule === "duplication" && (e.type !== "copy" ||
        typeof e.path !== "string" || !Number.isInteger(e.line))) throw new Error();
  }
}

function parseReport(report) {
  if (report.kind !== "overview" || report.schema_version !== 1 || report.status !== "complete" ||
      !Array.isArray(report.priorities)) throw new Error();
  if (!Array.isArray(report.findings) || !Array.isArray(report.review?.findings) ||
      !Number.isInteger(report.parsed)) throw new Error();
  report.findings.forEach(checkFinding);
  const indexed = new Set();
  const supporting = new Set();
  const next = report.priorities.map((ref, i) => {
    const health = Array.isArray(ref.findings);
    const items = (health ? ref.findings : [ref.review]).map(index => {
      const key = (health ? "health" : "review") + index;
      if (!Number.isInteger(index) || indexed.has(key)) throw new Error();
      indexed.add(key);
      const item = (health ? report.findings : report.review.findings)[index];
      if (!item) throw new Error();
      if (health) return item;
      if (item.private_callers && !Array.isArray(item.private_callers)) throw new Error();
      if (typeof item?.path !== "string" || !Number.isInteger(item.line) ||
          typeof item.kind !== "string" || !item.kind || (item.reason && typeof item.reason !== "string")) throw new Error();
      return item;
    });
    let related;
    const link = ref.related_duplication;
    if (link) {
      const indexes = [link.finding, link.other_finding, link.copy, link.other_copy];
      if (!indexes.every(Number.isInteger) || link.copy === link.other_copy) throw new Error();
      const duplicate = report.findings[link.finding];
      const other = report.findings[link.other_finding];
      related = duplicate.evidence[link.other_copy];
      if (!items.some(f => f.rule?.endsWith("-complexity")) || items.includes(other) ||
          duplicate.rule !== "duplication" || !duplicate.evidence[link.copy] ||
          !related || !other.rule.endsWith("-complexity")) throw new Error();
      supporting.add("health" + link.finding);
      supporting.add("health" + link.other_finding);
    }
    const first = items[0];
    const block = ref.shared_block;
    if (block) checkFinding({...block, rule: "duplication", path: first.path, line: first.line});
    const copy = block ? block.primary_copy ?? 0 : ref.primary_copy;
    let primary = first;
    if (copy !== undefined) {
      if (first.rule !== "duplication" || !Number.isInteger(copy)) throw new Error();
      primary = (block || first).evidence[copy];
      if (!primary) throw new Error();
    }
    const label = {test: "tests/fixtures", generated: "generated", composer: "Composer", route_registration: "route registration", migration: "migration"};
    const suffix = Object.hasOwn(label, ref.source) ? " · " + label[ref.source] : "";
    const location = primary.path + ":" + primary.line + suffix;
    const symbol = first.symbol || (first.class ? first.class + "::" : "") + first.name;
    const title = first.rule === "duplication" ? "Duplicate code" : symbol;
    const search = [location, title, ref.enclosing_symbol, related?.path, first.path + ":" + first.line,
      ...items.flatMap(f => [ruleName(f), (f.rule || f.kind).replaceAll("_", "-"),
      ...(f.evidence || []).map(e => e.path)])].join(" ").toLowerCase();
    return {items, title, location, search, ref, related, rank: i + 1};
  });
  // Focused overviews retain linked evidence even when its group is filtered out.
  if (report.selection) {
    if (!Number.isSafeInteger(report.selection.matching_groups) ||
        report.selection.matching_groups < next.length) throw new Error();
    for (const id of supporting) indexed.add(id);
  }
  if (indexed.size !== report.findings.length + report.review.findings.length) throw new Error();
  const exclusions = report.settings?.exclude ?? [];
  const matches = report.review.excluded ?? [];
  const lengthPaths = report.settings?.exclude_from_function_lines ?? [];
  const duplicatePaths = report.settings?.exclude_from_duplication ?? [];
  if (![exclusions, matches, lengthPaths, duplicatePaths].every(paths => Array.isArray(paths) &&
      paths.every(path => typeof path === "string"))) throw new Error();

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
  if (report.review.uncertain) {
    const {functions, private_methods} = report.review.uncertain;
    notes.push("Uncertain · " + functions + " functions · " + private_methods + " private methods");
  }
  const selection = report.selection;
  const focus = selection ? [
    "Focused report", selection.path, selection.rule, selection.top && "Top " + selection.top,
    next.length + " of " + selection.matching_groups + " matching groups"
  ].filter(Boolean).join(" · ") : "";
  return {groups: next, notes, focus};
}

const tour = {
  shippingFee: {
    title: "Follow the nested decisions",
    why: "Each nested if costs one more point than the last. The three checks add up to 6, twice the configured limit.",
    action: "Test the four paths first. Return null early when the cart isn’t ready or the region isn’t local, then check the express rate.",
    end: 13
  },
  checkout: {
    title: "Read the call site",
    why: "Six arguments can be hard to follow. Can you tell what true and null mean without reading the function signature?",
    action: "Compare the call with the signature. Try naming the express and coupon arguments before deciding whether to group any parameters.",
    end: 6
  },
  legacyDiscount: {
    title: "Verify a possible dead end",
    why: "Briarpatch found the declaration but no reference in the scanned files. A dynamic caller could still use it.",
    action: "Search for the name in templates, hooks and configuration. Confirm how discounts are applied before removing anything.",
    end: 11
  }
};

function ruleName(item) {
  const rule = item.rule || item.kind.replaceAll("_", "-");
  if (rule === "function" || rule === "private-method") return "Possibly unused";
  return rule[0].toUpperCase() + rule.slice(1).replaceAll("-", " ");
}

function source(parent, sources, path, start, end, evidence) {
  const pre = append(parent, "pre", "");
  pre.setAttribute("aria-label", path);
  const lines = sources[path].split("\n");
  for (let n = start; n <= end; n++) {
    const row = append(pre, "code", "");
    append(row, "span", n);
    append(row, "span", lines[n - 1]);
    const decision = evidence.find(e => e.line === n && e.points);
    if (decision) append(row, "b", "+" + decision.points);
  }
}

function evidenceText(e) {
  switch (e.type) {
    case "copy": return e.path + ":" + e.line + ":" + e.column + " – " + e.end_line + ":" + e.end_column;
    case "lines": return "Lines " + e.first + "–" + e.last +
      (e.nested_lines ? " · " + e.nested_lines + " nested lines" : "");
    case "deepest": return "Deepest nesting on line " + e.line;
    case "path":
    case "decision": return "Line " + e.line + " · " + e.kind +
      (e.nesting == null ? "" : " · nesting " + e.nesting) + " · +" + e.points;
    default: return e.type.replaceAll("_", " ");
  }
}

function evidence(parent, item) {
  const rule = item.rule || item.kind.replaceAll("_", "-");
  const section = append(parent, "section", "");
  append(section, "h3", ruleName(item) + (item.rule ? " · " + item.score + " (limit " + item.limit + ")" : ""));
  if (item.origin) append(section, "p", "Origin · " + item.origin);
  for (const caller of item.private_callers || []) {
    append(section, "code", "Private caller · " + caller.name + " on line " + caller.line);
  }
  const wrapper = item.possible_wrapper;
  if (wrapper) append(section, "code", "Possible wrapper · " + wrapper.wrapper + " · " + wrapper.path + ":" + wrapper.line);
  if (item.reason) append(section, "p", item.reason.replaceAll("_", " "));
  for (const e of item.evidence || []) append(section, "code", evidenceText(e));
  append(section, "p", Object.hasOwn(suggestions, rule) ? suggestions[rule] :
    "Check templates, hooks and indirect callers before considering removal.");
  append(section, "code", "briarpatch explain " + rule);
}

function init() {
  const list = byId("list");
  const detail = byId("detail");
  const filter = byId("filter");
  const sample = byId("sample");
  const sources = JSON.parse(sample.dataset.sources);
  const back = byId("back");
  const next = byId("next");
  let groups, visible, current, guided;
  let request = 0;

  function select(index, moveFocus = false) {
    current = index;
    list.querySelector('[aria-pressed=true]')?.setAttribute("aria-pressed", "false");
    const button = list.children[index];
    button?.setAttribute("aria-pressed", "true");
    detail.replaceChildren();
    const group = visible[index];
    back.disabled = index === 0;
    next.disabled = !guided && index === visible.length - 1;
    next.textContent = !group ? "Restart tour" :
      guided && index === visible.length - 1 ? "Finish tour →" : "Next →";
    byId("progress").textContent = group ? (guided ? "Tour " : "") + (index + 1) + " of " + visible.length : "";
    if (!group) {
      append(detail, "h2", "Try it on your project");
      append(detail, "p", "Start with the highest ranked group. Check the evidence, make one change and run the scan again.");
      append(detail, "code", "vendor/bin/briarpatch --format json > report.json");
      const guide = append(detail, "a", "Run your first check →");
      guide.href = "../docs/";
    } else {
      const {items, title, location, related, ref} = group;
      const first = items[0];
      const step = guided && tour[title];
      append(detail, "small", location + (ref.enclosing_symbol ? " · inside " + ref.enclosing_symbol : ""));
      append(detail, "h2", step ? step.title : title);
      if (step) {
        append(detail, "p", step.why);
        const metrics = append(detail, "div", "");
        metrics.className = "metrics";
        for (const f of items) append(metrics, "span", ruleName(f) +
          (f.rule ? "  " + f.score + " (limit " + f.limit + ")" : " · verify callers"));
        if (title === "checkout") {
          append(detail, "small", "index.php:1");
          source(detail, sources, "index.php", 1, 1, []);
          append(detail, "small", location);
        }
        source(detail, sources, first.path, first.line, step.end, first.evidence || []);
        const tip = append(detail, "p", "");
        tip.className = "tip";
        append(tip, "strong", "Try this. ");
        tip.append(step.action);
      } else {
        if (related) append(detail, "p", "Shared code with " + related.path + ":" + related.line);
        if (ref.parameter_usage?.positional && ref.parameter_usage.named) {
          const u = ref.parameter_usage;
          append(detail, "p", u.calls + " calls · positional " + u.positional.min + "–" +
            u.positional.max + " · named " + u.named.min + "–" + u.named.max);
        }
        let originals = detail;
        if (ref.shared_block) {
          evidence(detail, {...first, ...ref.shared_block});
          originals = append(detail, "details", "");
          append(originals, "summary", "Original matches");
        }
        for (const item of items) evidence(originals, item);
      }
    }
    if (moveFocus) {
      button?.scrollIntoView({block: "nearest"});
      detail.focus({preventScroll: true});
      detail.scrollIntoView({block: detail.offsetHeight > window.innerHeight ? "start" : "nearest"});
    }
  }

  function render() {
    const term = filter.value.trim().toLowerCase();
    visible = groups.filter(group => group.search.includes(term));
    list.replaceChildren();
    for (const [i, group] of visible.entries()) {
      const button = append(list, "button", "");
      append(button, "b", String(group.rank).padStart(2, "0"));
      append(button, "strong", group.title);
      append(button, "small", ruleName(group.items[0]));
      append(button, "small", group.location);
      button.setAttribute("aria-pressed", "false");
      button.onclick = () => select(i, true);
    }
    byId("count").textContent = visible.length + (term ? " / " + groups.length : "");
    next.parentElement.hidden = !visible.length;
    list.scrollTop = 0;
    if (visible.length) select(0);
    else detail.textContent = groups.length ? "No matches. Try a different filter." :
      "No ranked groups in this view. Check filters, enabled rules and scan coverage.";
  }

  function load(report, name) {
    const parsed = parseReport(report);
    groups = parsed.groups;
    guided = name === undefined;
    sample.textContent = guided ? "Restart tour" : "Sample tour";
    byId("stats").textContent = (name ?? "Sample checkout") + " · " + report.parsed +
      (report.parsed === 1 ? " PHP file" : " PHP files") + " · Advisory";
    byId("selection").hidden = !parsed.focus;
    byId("selection").textContent = parsed.focus;
    const scope = byId("scope");
    scope.replaceChildren();
    append(scope, "p", "Limits · " + report.configuration);
    for (const note of parsed.notes) append(scope, "p", note);
    filter.value = "";
    byId("error").textContent = "";
    render();
  }

  filter.oninput = render;
  back.onclick = () => select(current - 1, true);
  next.onclick = () => current === visible.length ? sample.click() : select(current + 1, true);
  sample.onclick = () => {
    request++;
    load(JSON.parse(sample.dataset.report));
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
  sample.click();
}

if (typeof document === "undefined") module.exports = parseReport;
else init();
