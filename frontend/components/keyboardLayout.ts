export type KeyboardKeyDef = {
  key: string;
  label: string;
  size?: number;
  area?: string;
};
export const keyboardRows: KeyboardKeyDef[][] = [
  [
    { key: String.fromCharCode(96), label: "~" },
    ...Array.from({ length: 10 }, (_, i) => ({
      key: String((i + 1) % 10),
      label: String((i + 1) % 10),
    })),
    { key: "-", label: "−" },
    { key: "=", label: "=" },
    { key: "backspace", label: "⌫", size: 1.8 },
  ],
  [
    { key: "tab", label: "Tab", size: 1.5 },
    ...Array.from("qwertyuiop", (k) => ({
      key: k,
      label: k.toUpperCase(),
    })),
    { key: "[", label: "[" },
    { key: "]", label: "]" },
    { key: "backslash", label: "\\", size: 1.3 },
  ],
  [
    { key: "caps_lock", label: "Caps", size: 1.8 },
    ...Array.from("asdfghjkl", (k) => ({
      key: k,
      label: k.toUpperCase(),
    })),
    { key: ";", label: ";" },
    { key: "'", label: "'" },
    { key: "enter", label: "Enter", size: 2.1 },
  ],
  [
    { key: "shift_l", label: "Shift", size: 2.2 },
    ...Array.from("zxcvbnm", (k) => ({
      key: k,
      label: k.toUpperCase(),
    })),
    { key: ",", label: "," },
    { key: ".", label: "." },
    { key: "/", label: "/" },
    { key: "shift_r", label: "Shift", size: 2.7 },
  ],
  [
    { key: "ctrl_l", label: "Ctrl", size: 1.4 },
    { key: "meta", label: "Win", size: 1.2 },
    { key: "alt_l", label: "Alt", size: 1.2 },
    { key: "space", label: "Space", size: 5.0 },
    { key: "alt_r", label: "Alt", size: 1.2 },
    { key: "meta_r", label: "Win", size: 1.2 },
    { key: "menu", label: "Menu", size: 1.2 },
    { key: "ctrl_r", label: "Ctrl", size: 1.4 },
  ],
];
export const functionKeys: KeyboardKeyDef[] = [
  { key: "esc", label: "Esc" },
  ...Array.from({ length: 12 }, (_, i) => ({
    key: "f" + (i + 1),
    label: "F" + (i + 1),
  })),
];
export const systemKeys: KeyboardKeyDef[] = [
  { key: "print_screen", label: "PrtSc" },
  { key: "scroll_lock", label: "Scroll" },
  { key: "pause", label: "Pause" },
];
export const navKeys: KeyboardKeyDef[] = [
  { key: "insert", label: "Ins", area: "1 / 1" },
  { key: "home", label: "Home", area: "1 / 2" },
  { key: "page_up", label: "PgUp", area: "1 / 3" },
  { key: "delete", label: "Del", area: "2 / 1" },
  { key: "end", label: "End", area: "2 / 2" },
  { key: "page_down", label: "PgDn", area: "2 / 3" },
];
export const arrowKeys: KeyboardKeyDef[] = [
  { key: "up", label: "↑", area: "1 / 2" },
  { key: "left", label: "←", area: "2 / 1" },
  { key: "down", label: "↓", area: "2 / 2" },
  { key: "right", label: "→", area: "2 / 3" },
];
export const functionZoneKeys: KeyboardKeyDef[] = [
  ...systemKeys.map((item, i) => ({ ...item, area: `1 / ${i + 1}` })),
  ...navKeys.map((item, i) => ({
    ...item,
    area: `${Math.floor(i / 3) + 2} / ${(i % 3) + 1}`,
  })),
  { ...arrowKeys[0], area: "4 / 2" },
  ...arrowKeys.slice(1).map((item, i) => ({
    ...item,
    area: `5 / ${i + 1}`,
  })),
];
export const numpadKeys: KeyboardKeyDef[] = [
  { key: "numpad_lock", label: "Num", area: "1 / 1" },
  { key: "numpad_divide", label: "/", area: "1 / 2" },
  { key: "numpad_multiply", label: "×", area: "1 / 3" },
  { key: "numpad_subtract", label: "−", area: "1 / 4" },
  { key: "numpad7", label: "7", area: "2 / 1" },
  { key: "numpad8", label: "8", area: "2 / 2" },
  { key: "numpad9", label: "9", area: "2 / 3" },
  { key: "numpad_add", label: "+", area: "2 / 4 / 4 / 5" },
  { key: "numpad4", label: "4", area: "3 / 1" },
  { key: "numpad5", label: "5", area: "3 / 2" },
  { key: "numpad6", label: "6", area: "3 / 3" },
  { key: "numpad1", label: "1", area: "4 / 1" },
  { key: "numpad2", label: "2", area: "4 / 2" },
  { key: "numpad3", label: "3", area: "4 / 3" },
  { key: "numpad_enter", label: "Enter", area: "4 / 4 / 6 / 5" },
  { key: "numpad0", label: "0", area: "5 / 1 / 6 / 3" },
  { key: "numpad_decimal", label: ".", area: "5 / 3" },
];
export const mouseZones = [
  { key: "m_left", label: "左键", className: "mouse-left" },
  { key: "m_right", label: "右键", className: "mouse-right" },
  { key: "m_middle", label: "中键", className: "mouse-middle" },
  { key: "m_x2", label: "左前侧键", className: "mouse-side-one" },
  { key: "m_x1", label: "左后侧键", className: "mouse-side-two" },
  { key: "m_unknown_3", label: "右前侧键", className: "mouse-right-side-one" },
  { key: "m_unknown_4", label: "右后侧键", className: "mouse-right-side-two" },
  { key: "m_scroll_up", label: "滚轮↑", className: "mouse-scroll-up" },
  { key: "m_scroll_down", label: "滚轮↓", className: "mouse-scroll-down" },
  { key: "m_scroll_left", label: "滚轮←", className: "mouse-scroll-left" },
  { key: "m_scroll_right", label: "滚轮→", className: "mouse-scroll-right" },
];
export const mouseCompactLabels: Record<string, string> = {
  m_left: "左键",
  m_right: "右键",
  m_middle: "中键",
  m_x1: "左后",
  m_x2: "左前",
  m_unknown_3: "右前",
  m_unknown_4: "右后",
  m_scroll_up: "滚↑",
  m_scroll_down: "滚↓",
  m_scroll_left: "滚←",
  m_scroll_right: "滚→",
};
export const MOUSE_OUTLINE_PATH =
  "M 0.4118 0.0165 C 0.4356 0.0128 0.4275 0.0159 0.4314 0.0165 C 0.4353 0.017 0.434 0.0161 0.4346 0.0201 C 0.4353 0.0242 0.4337 0.0348 0.4346 0.0403 C 0.4356 0.0458 0.4373 0.0527 0.4412 0.0531 C 0.4451 0.0535 0.4412 0.044 0.4575 0.0421 C 0.4739 0.0403 0.5235 0.0416 0.5392 0.0421 C 0.5549 0.0427 0.549 0.044 0.5523 0.0458 C 0.5556 0.0476 0.5572 0.0568 0.5588 0.0531 C 0.5605 0.0495 0.5588 0.0299 0.5621 0.0238 C 0.5654 0.0178 0.5647 0.0161 0.5784 0.0165 C 0.5922 0.0168 0.6056 0.0187 0.6438 0.0256 C 0.682 0.0326 0.7703 0.0507 0.8072 0.0586 C 0.8441 0.0665 0.8546 0.0692 0.866 0.0733 C 0.8775 0.0773 0.8709 0.081 0.8758 0.0824 C 0.8807 0.0839 0.8889 0.0806 0.8954 0.0824 C 0.902 0.0842 0.9101 0.0892 0.915 0.0934 C 0.9199 0.0976 0.9225 0.1022 0.9248 0.1081 C 0.9271 0.1139 0.9281 0.1031 0.9281 0.1282 C 0.9281 0.1533 0.9271 0.2222 0.9248 0.2582 C 0.9225 0.2943 0.9167 0.3037 0.915 0.3443 C 0.9134 0.385 0.9118 0.4474 0.915 0.5018 C 0.9183 0.5562 0.9314 0.626 0.9346 0.6703 C 0.9379 0.7147 0.9363 0.7454 0.9346 0.7674 C 0.933 0.7894 0.9297 0.7903 0.9248 0.8022 C 0.9199 0.8141 0.9134 0.8269 0.9052 0.8388 C 0.8971 0.8507 0.8879 0.8621 0.8758 0.8736 C 0.8637 0.8852 0.8471 0.8989 0.8333 0.9084 C 0.8196 0.9179 0.8127 0.9218 0.7941 0.9304 C 0.7755 0.939 0.7395 0.9533 0.7222 0.9597 C 0.7049 0.9661 0.715 0.9639 0.6895 0.9689 C 0.6641 0.9738 0.6078 0.9853 0.5686 0.989 C 0.5294 0.9927 0.4876 0.9921 0.4542 0.9908 C 0.4209 0.9896 0.3997 0.9872 0.3693 0.9817 C 0.3389 0.9762 0.2964 0.9652 0.2712 0.9579 C 0.2461 0.9505 0.2392 0.9478 0.219 0.9377 C 0.1987 0.9277 0.1699 0.9121 0.1503 0.8974 C 0.1307 0.8828 0.1137 0.8654 0.1013 0.8498 C 0.0889 0.8342 0.0817 0.8201 0.0752 0.804 C 0.0686 0.7879 0.0627 0.8031 0.0621 0.7527 C 0.0614 0.7024 0.0676 0.5471 0.0719 0.5018 C 0.0761 0.4566 0.0856 0.4866 0.0882 0.4817 C 0.0908 0.4767 0.0899 0.4758 0.0882 0.4725 C 0.0866 0.4692 0.081 0.4749 0.0784 0.4615 C 0.0758 0.4482 0.0729 0.4084 0.0719 0.3919 C 0.0709 0.3755 0.0703 0.3705 0.0719 0.3626 C 0.0735 0.3548 0.081 0.3595 0.0817 0.3443 C 0.0824 0.3291 0.0758 0.3119 0.0752 0.2711 C 0.0745 0.2302 0.0742 0.1304 0.0784 0.0989 C 0.0827 0.0674 0.0938 0.0855 0.1013 0.0824 C 0.1088 0.0793 0.1193 0.0821 0.1242 0.0806 C 0.1291 0.0791 0.1036 0.0802 0.1307 0.0733 C 0.1578 0.0663 0.2408 0.048 0.2876 0.0385 C 0.3343 0.0289 0.3879 0.0201 0.4118 0.0165 Z";
