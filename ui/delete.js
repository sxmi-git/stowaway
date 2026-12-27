"use strict";
// Deleting: asks first, shows how far it is, and takes what is gone off the
// page. What may be deleted is decided in src/delete.rs, not here.

let asking = null; // the box that is open: { box, running, line, bar, files }

const nameOf = (path) => path.split("\\").pop();
const quoted = (path) => `“${nameOf(path)}”`;

function openBox() {
  if (asking) return;
  const box = el("dialog.asking.panel", { "aria-labelledby": "asked" });
  asking = { box, running: false };
  // The keys of the page behind it are not meant.
  box.onkeydown = (e) => e.stopPropagation();
  box.oncancel = (e) => { e.preventDefault(); dismiss(); };
  document.body.append(box);
  box.showModal();
}

function closeBox() {
  clearTimeout(asking?.soon);
  if (!asking) return;
  const { box } = asking;
  asking = null;
  // It fades in and out in style.css.
  box.close();
  setTimeout(() => box.remove(), calm() ? 0 : SOON);
}

// Leaves everything as it is.
function dismiss() {
  if (!asking || asking.running) return;
  ask(asking.measuring ? "stop" : "forget");
  closeBox();
}

function fillBox(title, ...rest) {
  const { box } = asking;
  const was = box.firstChild ? box.offsetHeight : 0;
  box.replaceChildren(el("h2", { id: "asked" }, title), ...rest.flat().filter(Boolean));
  // Grows to its new height instead of jumping there.
  const now = box.offsetHeight;
  if (was && was !== now) {
    move(box, [{ height: `${was}px` }, { height: `${now}px` }], SOON);
    for (const part of [...box.children].slice(2)) appear(part);
  }
}
const answers = (...buttons) => el("div.row-of-buttons", null, buttons.filter(Boolean));

// Waits for the program to say yes or no and how much it is.
function doomed(d) {
  const what = d.many === 1 ? quoted(d.paths[0]) : count(d.many, "thing");
  const title = d.contents ? `Empty ${what}?` : `Delete ${d.copy ? "this copy of " : ""}${what}?`;
  openBox();
  asking.measuring = d.files == null && !d.problem;
  const paths = el("ul.paths", null, d.paths.map((path) => el("li", { title: path }, path)),
    d.many > d.paths.length && el("li", null, `and ${d.many - d.paths.length} more`));

  if (d.problem) {
    fillBox(`${what} can't be deleted here`.replace(/^./, (c) => c.toUpperCase()), paths, el("p", null, d.problem),
      answers(el("button.button.main", { onclick: dismiss, autofocus: true }, "OK")));
  } else if (asking.measuring) {
    asking.line = el("p.soft", { role: "status" }, d.copy ? "Checking that another copy is the same." : "Adding up what is in it.");
    fillBox(title, paths, asking.line, answers(el("button.button", { onclick: dismiss }, "Cancel")));
  } else {
    const start = (bin) => () => run(d, bin);
    fillBox(title, paths,
      el("p.amount", null, el("span.figure", null, size(d.bytes)), d.files !== 1 && el("span.soft", null, count(d.files, "file"))),
      d.notes.map((text) => el("p", null, text)),
      d.how.length > 0 && !d.contents && d.how.map((text) => el("p", null, text)),
      d.copy && el("p", null, "Another copy with the same contents stays where it is."),
      el("p.soft", null, !d.bin ? "The Recycle Bin has no room for this, so it can only be deleted for good."
        : "From the Recycle Bin you can still get it back. The space comes free when the bin is emptied."),
      answers(
        d.bin && el("button.button.main", { onclick: start(true), autofocus: true }, icon("bin"), "Move to Recycle Bin"),
        el("button.button.risk", { onclick: start(false) }, "Delete for good"),
        el("button.button", { onclick: dismiss, autofocus: !d.bin }, "Cancel")));
  }
  asking.box.querySelector("[autofocus]")?.focus();
}

function run(d, bin) {
  if (!asking || asking.running) return;
  Object.assign(asking, { running: true, files: bin ? 0 : d.files });
  asking.line = el("p.soft", { role: "status" }, "Starting.");
  asking.bar = el("i");
  fillBox(bin ? "Moving to the Recycle Bin" : "Deleting",
    asking.files > 1 && el("div.bar", null, asking.bar), asking.line,
    answers(el("button.button", { onclick: () => ask("stop"), autofocus: true }, "Stop")));
  say();
  ask("delete", { bin });
}

// One sentence for what happened and one for each reason something stayed.
function outcome(r) {
  const parts = [];
  if (r.stopped) parts.push("Stopped.");
  if (r.files || r.bytes || r.done) {
    parts.push(r.bin ? `Moved ${size(r.bytes)} to the Recycle Bin. Empty it in Free up space to get the room back.` : `Deleted ${size(r.bytes)} for good.`);
  } else if (!r.stopped) parts.push("Nothing was deleted.");
  const some = (n, one, many) => n && parts.push(n === 1 ? one : `${n.toLocaleString("en-GB")} ${many}`);
  some(r.in_use, "One thing is in use, so it stayed. Close the program it belongs to and try again.", "things are in use, so they stayed. Close the programs they belong to and try again.");
  const admin = known.admin ? "" : " You can restart Stowaway as one in Settings.";
  some(r.denied, `One thing needs an administrator to delete it.${admin}`, `things need an administrator to delete them.${admin}`);
  some(r.no_bin, "The Recycle Bin had no room for it.", "things didn't fit in the Recycle Bin.");
  some(r.other, "One thing couldn't be deleted.", "things couldn't be deleted.");
  return parts.join(" ");
}

const progressed = hear.progress;
Object.assign(hear, {
  doomed(d) {
    clearTimeout(asking?.soon ?? hear.soon);
    // Usually the answer follows at once, and then this would only flash.
    if (d.files == null && !d.problem && !asking) hear.soon = setTimeout(() => doomed(d), 180);
    else doomed(d);
  },
  spared() { clearTimeout(hear.soon); closeBox(); },
  progress(p) {
    if (!asking) return progressed(p);
    if (asking.running) {
      asking.line.textContent = asking.files ? `${count(p.files, "file")} of ${asking.files.toLocaleString("en-GB")} done.` : p.files ? `${count(p.files, "thing")} moved.` : "Windows is working on it.";
      if (asking.files) asking.bar.style.width = `${Math.min(100, (p.files / asking.files) * 100)}%`;
    } else if (asking.measuring && p.files) {
      asking.line.textContent = `${count(p.files, "file")} so far, ${size(p.bytes)}.`;
    }
  },
  deleted(r) {
    closeBox();
    say(outcome(r));
    if (state.same) {
      for (const [g, n] of r.copies) {
        const group = state.same.groups[g];
        if (!group?.paths[n]) continue;
        if (group.paths.filter(Boolean).length > 1) state.same.extra -= group.size;
        group.paths[n] = "";
      }
    }
    if (r.found && state.found) {
      Object.assign(state.found, r.found);
      state.open = -1;
      if (state.page === "storage" && !state.scan) state.tree ? prune(r.cuts) : recut();
      popAgain(r.cuts);
    }
    if (state.page === "search" && page) seek();
    if (state.page === "copies" && r.copies.length) drawCopies();
  },
});
const failed = hear.failed;
hear.failed = () => { clearTimeout(hear.soon); closeBox(); failed(); };
