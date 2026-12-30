// The home page and tram share a choice for the lifetime of this tab.
export function bindThemes(group: HTMLElement, change: (theme: number) => void) {
  const buttons = group.querySelectorAll("button");
  let selected = 0;
  try {
    const saved = Number(sessionStorage.getItem("grif-theme"));
    if (Number.isInteger(saved) && buttons[saved]) selected = saved;
  } catch {
    // Storage can be blocked. Switching still works on the current page.
  }
  const mark = () => buttons.forEach((button, i) => (button.ariaPressed = String(i === selected)));
  mark();
  buttons.forEach((button, i) => {
    button.onclick = () => {
      if (selected === i) return;
      selected = i;
      mark();
      change(i);
      try {
        sessionStorage.setItem("grif-theme", String(i));
      } catch {
        // The next page will start at sunset.
      }
    };
  });
  return selected;
}
