"use strict";
// Newer versions: a panel on the start page and in Settings, and a dot in the
// menu. The program does the asking, downloading and installing.

// `at` is what is going on: nothing, "asking", "getting" or "ready".
const news = { version: "", notes: "", problem: "", asked: false, at: "", got: 0, size: 0 };

function newsPanel(always) {
  const box = el("div.wide.panel.news");
  box.always = always;
  fillNews(box);
  return box;
}

function fillNews(box) {
  const update = (label) => el("button.button.main", { onclick: startUpdate }, icon("down"), label);
  const stop = () => el("button.button", { onclick: () => ask("stop") }, "Stop");
  const title = news.version ? `Stowaway ${news.version} is out` : `This is Stowaway ${known.version}`;
  let [line, button] = [news.problem, null];
  if (news.at === "getting") {
    [line, button] = [`Downloading, ${size(news.got)} of ${size(news.size)}.`, stop()];
  } else if (news.at === "ready") {
    line = "Windows asks for permission next. Then Stowaway closes and the new one opens.";
  } else if (news.at === "asking") {
    line = "Asking GitHub.";
  } else if (news.version) {
    line ||= news.notes || `You have ${known.version}.`;
    button = update(news.problem ? "Try again" : "Update");
  } else {
    if (news.asked) line ||= "There is no newer version.";
    button = el("button.button", { onclick: checkNow }, "Check now");
  }
  box.hidden = !box.always && !news.version;
  box.replaceChildren(el("div", null,
    el("h2", null, title), line && el("p.soft", { role: "status" }, line),
    box.always && el("label.tick", null, el("input", {
      type: "checkbox", checked: settings.updates,
      onchange: (e) => { settings.updates = e.target.checked; ask("save", settings); },
    }), "Look for a new version on GitHub once a day")), button || "");
}

function showNews() {
  for (const box of main.querySelectorAll(".news")) fillNews(box);
  document.querySelector('nav [data-page="settings"]').classList.toggle("new", !!news.version);
}

function checkNow() {
  Object.assign(news, { at: "asking", problem: "" });
  showNews();
  ask("check", { now: true });
}

function startUpdate() {
  Object.assign(news, { at: "asking", problem: "" });
  showNews();
  ask("update");
}

// What a release says about itself is written for its page on GitHub.
const plainly = (notes) => {
  const lines = (notes || "").split("\n").map((l) => l.replace(/^\s*[-*+]\s+|[*_`>\r]+/g, "").trim());
  const text = lines.filter((l) => l && !l.startsWith("#")).map((l) => (/[.!?:]$/.test(l) ? l : `${l}.`)).join(" ");
  return text.length > 220 ? `${text.slice(0, 220).replace(/\s\S*$/, "")}…` : text;
};

const before = { ...hear };
Object.assign(hear, {
  update({ version, notes, problem, asked }) {
    if (news.at && news.at !== "asking") return;
    news.at = "";
    if (problem) news.problem = problem;
    else Object.assign(news, { version: version || "", notes: plainly(notes), problem: "" });
    news.asked ||= !!asked && !problem;
    showNews();
  },
  updating({ size: all, ready }) {
    Object.assign(news, ready ? { at: "ready" } : { at: "getting", size: all, got: 0 });
    showNews();
  },
  updated({ version, problem }) {
    Object.assign(news, { at: "", problem: problem || "" });
    // Only seen if this copy isn't the one that was replaced.
    if (version) Object.assign(news, { version: "", problem: `Stowaway ${version} is installed. Open that one from the Start menu.` });
    showNews();
  },
  progress(p) {
    if (news.at !== "getting") return before.progress(p);
    news.got = p.bytes;
    showNews();
  },
  // Something else was running, so nothing was started.
  message(m) { if (news.at === "asking") { news.at = ""; showNews(); } before.message(m); },
  failed() { news.at = ""; showNews(); before.failed(); },
});
