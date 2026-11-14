// While the left button is held anywhere, the paw cursor squeezes into a fist (theme.css).
const root = document.documentElement;
window.addEventListener("pointerdown", (e) => {
  if (e.button === 0) root.classList.add("pressing");
});
for (const type of ["pointerup", "pointercancel", "blur"]) {
  window.addEventListener(type, () => root.classList.remove("pressing"));
}
