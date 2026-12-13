import init, { BrowserEditor } from "./pkg/pixelee_web.js";

const pick = (id) => document.getElementById(id);
const canvas = pick("canvas");
const ctx = canvas.getContext("2d");
const input = pick("file");
const status = pick("status");
let editor;
let name = "Untitled";
let stroke;
let loading = false;

function refresh() {
  for (let patch = editor.take_patch(); patch; patch = editor.take_patch()) {
    try {
      const pixels = new Uint8ClampedArray(patch.rgba());
      ctx.putImageData(new ImageData(pixels, patch.width(), patch.height()), patch.x(), patch.y());
    } finally {
      patch.free();
    }
  }
  pick("document").textContent = name + " · " + editor.width() + " × " + editor.height();
}

function fit() {
  if (!editor) return;
  const width = document.querySelector("main").clientWidth - 30;
  const height = Math.max(180, window.innerHeight - 135);
  const scale = Math.min(12, width / editor.width(), height / editor.height());
  canvas.style.width = Math.max(1, Math.floor(editor.width() * scale)) + "px";
  canvas.style.height = Math.max(1, Math.floor(editor.height() * scale)) + "px";
}

function useDocument(next, filename) {
  editor?.free();
  editor = next;
  name = filename;
  canvas.width = editor.width();
  canvas.height = editor.height();
  fit();
  refresh();
}

function action(run) {
  try {
    run();
    refresh();
  } catch (error) {
    status.textContent = String(error);
  }
}

function stopStroke(cancel) {
  if (!stroke) return;
  const current = stroke;
  stroke = undefined;
  action(() => cancel ? editor.cancel_stroke() : editor.end_stroke(current.color));
  if (canvas.hasPointerCapture(current.pointer)) canvas.releasePointerCapture(current.pointer);
}

function point(event) {
  const box = canvas.getBoundingClientRect();
  return [
    Math.min(canvas.width - 1, Math.max(0, Math.floor((event.clientX - box.left) * canvas.width / box.width))),
    Math.min(canvas.height - 1, Math.max(0, Math.floor((event.clientY - box.top) * canvas.height / box.height))),
  ];
}

canvas.addEventListener("pointerdown", (event) => {
  if (!editor || loading || stroke || event.button !== 0) return;
  event.preventDefault();
  const color = Number.parseInt(pick("color").value.slice(1), 16);
  const position = point(event);
  action(() => {
    editor.start_stroke(...position, color);
    stroke = { pointer: event.pointerId, color, position };
    canvas.setPointerCapture(event.pointerId);
  });
});

canvas.addEventListener("pointermove", (event) => {
  if (stroke?.pointer !== event.pointerId) return;
  const position = point(event);
  if (position.every((value, index) => value === stroke.position[index])) return;
  action(() => {
    editor.move_stroke(...position, stroke.color);
    stroke.position = position;
  });
});

for (const [type, cancel] of [["pointerup", false], ["pointercancel", true], ["lostpointercapture", true]]) {
  canvas.addEventListener(type, (event) => {
    if (stroke?.pointer === event.pointerId) stopStroke(cancel);
  });
}

pick("open").addEventListener("click", () => input.click());
input.addEventListener("change", async () => {
  const file = input.files[0];
  input.value = "";
  if (!file || loading) return;
  stopStroke(false);
  if (editor.modified() && !window.confirm("Open another sprite and discard edits in this tab?")) return;
  loading = true;
  status.textContent = "Opening " + file.name;
  try {
    const extension = /\.([^.]+)$/.exec(file.name)?.[1]?.toLowerCase() ?? "";
    const next = BrowserEditor.open(extension, new Uint8Array(await file.arrayBuffer()));
    useDocument(next, file.name);
    status.textContent = "Opened " + file.name;
  } catch (error) {
    status.textContent = String(error);
  } finally {
    loading = false;
  }
});

pick("download").addEventListener("click", () => {
  if (loading) return;
  stopStroke(false);
  action(() => {
    const bytes = editor.encode_ase();
    const url = URL.createObjectURL(new Blob([bytes], { type: "application/octet-stream" }));
    const link = document.createElement("a");
    link.href = url;
    link.download = name.replace(/\.[^.]+$/, "") + ".ase";
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 30_000);
    status.textContent = "Download requested for " + link.download;
  });
});

function history(redo) {
  if (!editor || loading) return;
  stopStroke(true);
  action(() => redo ? editor.redo() : editor.undo());
}
pick("undo").addEventListener("click", () => history(false));
pick("redo").addEventListener("click", () => history(true));
window.addEventListener("keydown", (event) => {
  if (!(event.ctrlKey || event.metaKey) || !["z", "y"].includes(event.key.toLowerCase())) return;
  if (event.target instanceof HTMLInputElement) return;
  event.preventDefault();
  history(event.shiftKey || event.key.toLowerCase() === "y");
});
window.addEventListener("resize", fit);

try {
  await init();
  useDocument(BrowserEditor.blank(), name);
  for (const id of ["open", "download", "undo", "redo"]) pick(id).disabled = false;
  status.textContent = "";
} catch (error) {
  status.textContent = "Could not start editor. " + String(error);
}
