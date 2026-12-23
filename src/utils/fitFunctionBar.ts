/** Hides shortcut labels, the longest first, until every button fits. */
export function fitFunctionBar(bar: HTMLElement) {
  function fit() {
    const buttons = [...bar.querySelectorAll('button')];
    for (const button of buttons) button.classList.remove('hide-shortcut');
    const gap = parseFloat(getComputedStyle(bar).columnGap) || 0;
    let space = bar.clientWidth - gap * (buttons.length - 1);
    const shortcuts: { button: HTMLElement; width: number }[] = [];
    for (const button of buttons) {
      const key = button.querySelector('kbd');
      const label = button.querySelector('span');
      if (!key || !label) continue;
      const style = getComputedStyle(button);
      const width =
        key.getBoundingClientRect().width + (parseFloat(style.columnGap) || 0);
      shortcuts.push({ button, width });
      space -=
        width +
        label.scrollWidth +
        (parseFloat(style.paddingLeft) || 0) +
        (parseFloat(style.paddingRight) || 0);
    }
    shortcuts.sort((a, b) => b.width - a.width);
    for (const { button, width } of shortcuts) {
      if (space >= 0) break;
      button.classList.add('hide-shortcut');
      space += width;
    }
  }
  const observer = new ResizeObserver(fit);
  observer.observe(bar);
  fit();
  return { destroy: () => observer.disconnect() };
}
