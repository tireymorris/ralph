const visible = (element) => element.getClientRects().length > 0;
const label = (element) => (element.innerText || element.value || element.getAttribute("aria-label") || "").trim();
const FIELDS = "input, textarea, select, [contenteditable]";
const bySelector = (target) => {
  try {
    return Array.from(document.querySelectorAll(target)).find((element) => !element.closest("head")) || null;
  } catch {
    return null;
  }
};
const byText = (target, candidates) => {
  const shown = Array.from(document.querySelectorAll(candidates)).filter(visible);
  return shown.find((element) => label(element) === target) || shown.reverse().find((element) => label(element).includes(target)) || null;
};
const clickable = (target) =>
  bySelector(target) || byText(target, "button, a, [role=button], input[type=submit], input[type=button], summary, label") || byText(target, "body *");
const field = (target) => {
  const found = bySelector(target);
  if (found && found.matches(FIELDS)) return found;
  const fields = Array.from(document.querySelectorAll(FIELDS));
  const named = Array.from(document.querySelectorAll("label")).find((element) => label(element) === target);
  if (named) return named.control || named.querySelector("input, textarea, select");
  return fields.find((element) => [element.placeholder, element.name, element.getAttribute("aria-label")].includes(target)) || null;
};
const missing = (target) => ({ error: `nothing on the page matches ${JSON.stringify(target)}` });
const inView = (element) => {
  const box = element.getBoundingClientRect();
  const middle = box.top + box.height / 2;
  return middle >= window.innerHeight * 0.2 && middle <= window.innerHeight * 0.65;
};
const found = (target, kind) => (kind === "field" ? field(target) : clickable(target));
const reveal = (target, kind) => {
  const element = found(target, kind);
  if (!element) return missing(target);
  const moved = !inView(element);
  if (moved) element.scrollIntoView({ behavior: "smooth", block: "center" });
  return { moved };
};
const pointer = () => {
  const known = document.getElementById("ralph-pointer");
  if (known) return known;
  const dot = document.createElement("div");
  dot.id = "ralph-pointer";
  dot.setAttribute("aria-hidden", "true");
  dot.style.cssText =
    "position:fixed;left:50%;top:50%;width:26px;height:26px;margin:-13px 0 0 -13px;border-radius:50%;" +
    "background:rgba(99,102,241,.28);border:2px solid rgba(99,102,241,.9);box-shadow:0 0 0 4px rgba(99,102,241,.15);" +
    "pointer-events:none;z-index:2147483647;transition:left .35s ease,top .35s ease";
  document.documentElement.appendChild(dot);
  dot.getBoundingClientRect();
  return dot;
};
const point = (target, kind) => {
  const element = found(target, kind);
  if (!element) return missing(target);
  const box = element.getBoundingClientRect();
  const dot = pointer();
  dot.style.left = `${box.left + Math.min(box.width / 2, 120)}px`;
  dot.style.top = `${box.top + box.height / 2}px`;
  return { ok: true };
};
const click = (target) => {
  const element = clickable(target);
  if (!element) return missing(target);
  if (!inView(element)) element.scrollIntoView({ block: "center" });
  element.click();
  return { ok: true };
};
const fill = (target, value) => {
  const element = field(target);
  if (!element) return missing(target);
  element.focus();
  if (element.isContentEditable) {
    element.textContent = value;
  } else {
    const setter = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(element), "value").set;
    setter.call(element, value);
  }
  element.dispatchEvent(new Event("input", { bubbles: true }));
  element.dispatchEvent(new Event("change", { bubbles: true }));
  return { ok: true };
};
const present = (target) => ({ value: Boolean(bySelector(target)) || document.body.innerText.includes(target) });
const text = (selector) => {
  const element = bySelector(selector);
  return element ? { value: element.innerText } : missing(selector);
};
