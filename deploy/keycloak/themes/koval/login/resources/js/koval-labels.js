// Keycloak's pages leave some fields without what a screen reader needs. This adds it without copying templates:
// 1. on the pages of the second factor some labels point at a field that is not there (for="form-vertical-name");
// 2. an error or a message on the page is not connected with the field it is about;
// 3. some pages say the same sentence as the title and again as the text.
for (const label of document.querySelectorAll(".pf-v5-c-form__group label[for]")) {
  if (document.getElementById(label.htmlFor)) continue;
  const field = label.closest(".pf-v5-c-form__group")?.querySelector("input:not([type=hidden])");
  if (field) label.htmlFor = field.id;
}
const describe = (field, text) => {
  if (!field || !text || !text.textContent.trim()) return;
  text.id ||= "koval-message";
  const ids = (field.getAttribute("aria-describedby") || "").split(" ").filter(Boolean);
  if (!ids.includes(text.id)) field.setAttribute("aria-describedby", [...ids, text.id].join(" "));
};
for (const field of document.querySelectorAll("input:not([type=hidden])")) {
  describe(field, field.closest(".pf-v5-c-form__group")?.querySelector('[id^="input-error-"]'));
}
describe(document.querySelector("input[autofocus], input#totp"), document.querySelector(".pf-v5-c-alert__title"));
const said = document.querySelector("#kc-info-message > p.instruction");
if (said && said.textContent.trim() === document.querySelector("#kc-page-title")?.textContent.trim()) said.hidden = true;
