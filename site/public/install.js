// The box works without this. It picks the visitor's system and adds Copy.
const box = document.querySelector(".install");
if (/Win/.test(navigator.platform)) box.querySelector("#on-windows").checked = true;

const copy = box.querySelector("button");
const said = box.querySelector("[role=status]");
let timer;
copy.hidden = false;
copy.addEventListener("click", async () => {
  const shown = box.querySelector("#on-windows").checked ? ".windows" : ".unix";
  const command = box.querySelector(`${shown} code`);
  try {
    await navigator.clipboard.writeText(command.textContent);
    copy.textContent = said.textContent = "Copied";
  } catch {
    // Not allowed to copy, so leave it selected for Ctrl+C.
    getSelection().selectAllChildren(command);
    copy.textContent = said.textContent = "Press Ctrl+C or Cmd+C";
  }
  clearTimeout(timer);
  timer = setTimeout(() => {
    copy.textContent = "Copy";
    said.textContent = "";
  }, 2500);
});
