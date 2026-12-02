const visible = (element) => element.getClientRects().length > 0;
const label = (element) => (element.innerText || element.value || element.getAttribute("aria-label") || "").trim();
const bySelector = (target) => {
  try {
    return document.querySelector(target);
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
  if (found) return found;
  const fields = Array.from(document.querySelectorAll("input, textarea, select, [contenteditable]"));
  const named = Array.from(document.querySelectorAll("label")).find((element) => label(element) === target);
  if (named) return named.control || named.querySelector("input, textarea, select");
  return fields.find((element) => [element.placeholder, element.name, element.getAttribute("aria-label")].includes(target)) || null;
};
const missing = (target) => ({ error: `nothing on the page matches ${JSON.stringify(target)}` });
const click = (target) => {
  const element = clickable(target);
  if (!element) return missing(target);
  element.scrollIntoView({ block: "center" });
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
