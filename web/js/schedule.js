// Scheduling from the browser: add, edit or remove an event, plan the week.
// Events go to the Second Brain calendar in Google, or stay here when Google is not connected.
"use strict";

Object.assign(STRINGS.en, {
  newEvent: "New event", eventTitle: "What", eventDate: "Day", allDay: "All day", startTime: "Start", endTime: "End",
  eventNote: "Note", addEvent: "Add event", eventAdded: "Event added", eventAddedLocal: "Event added here (Google is not connected)",
  removeEvent: "Remove", eventRemoved: "Removed", confirmRemoveEvent: "Remove “{t}” from the calendar?",
  planWeek: "Plan my week", planNothing: "The plan is up to date.", applyPlan: "Apply", planApplied: "Plan applied",
  planHint: "Work sessions placed in your free time, before each deadline.",
  editEvent: "Edit event", saveEvent: "Save", eventSaved: "Event updated", untilDate: "Until",
});
Object.assign(STRINGS.fr, {
  newEvent: "Nouvel événement", eventTitle: "Quoi", eventDate: "Jour", allDay: "Toute la journée", startTime: "Début", endTime: "Fin",
  eventNote: "Note", addEvent: "Ajouter", eventAdded: "Événement ajouté", eventAddedLocal: "Événement ajouté ici (Google n'est pas connecté)",
  removeEvent: "Retirer", eventRemoved: "Retiré", confirmRemoveEvent: "Retirer « {t} » du calendrier ?",
  planWeek: "Planifier ma semaine", planNothing: "Le planning est à jour.", applyPlan: "Appliquer", planApplied: "Planning appliqué",
  planHint: "Des sessions de travail placées dans ton temps libre, avant chaque échéance.",
  editEvent: "Modifier l'événement", saveEvent: "Enregistrer", eventSaved: "Événement modifié", untilDate: "Jusqu'au",
});

const hhmm = (min) => `${String(Math.floor(min / 60) % 24).padStart(2, "0")}:${String(min % 60).padStart(2, "0")}`;
const minutes = (v) => { const [h, m] = v.split(":").map(Number); return h * 60 + m; };

// Events that can be changed or removed from here (sessions are re-planned instead).
const editableEvent = (i) => i.kind !== "session" && /^(block|sbcal|local):|^primary$/.test(i.source || "");

// New event on `day` (at `at` minutes past midnight), or edit `item` ({source, id, title, start, end, all_day}).
function openEventForm(day = todayIso(), item = null, at = null, endAt = null) {
  const now = new Date();
  const from = item ? new Date(item.start) : null, to = item ? new Date(item.end) : null;
  const allDay = item ? Boolean(item.all_day || to - from >= 864e5) : false;
  const start = item && !allDay ? from.getHours() * 60 + from.getMinutes() : at != null ? at : Math.min(22 * 60, Math.ceil((now.getHours() * 60 + now.getMinutes() + 1) / 30) * 30);
  const end = item && !allDay ? start + Math.max(15, Math.round((to - from) / 6e4)) : endAt != null && endAt > start ? endAt : start + 60;
  const date = item ? isoDay(from) : day;
  const until = item && allDay ? isoDay(new Date(to - 1)) : date;
  $("#drawer-body").innerHTML = `
    <h2 class="drawer-title">${esc(t(item ? "editEvent" : "newEvent"))}</h2>
    <form id="ev-form">
      <div class="field"><label>${esc(t("eventTitle"))}</label><input class="input" id="ev-title" required autocomplete="off" value="${esc(item?.title || "")}"></div>
      <div class="row">
        <div class="field grow"><label>${esc(t("eventDate"))}</label><input class="input" type="date" id="ev-date" value="${esc(date)}" required></div>
        <div class="field grow" id="ev-until-f" ${allDay ? "" : "hidden"}><label>${esc(t("untilDate"))}</label><input class="input" type="date" id="ev-until" value="${esc(until)}"></div>
      </div>
      <label class="check-line"><input type="checkbox" id="ev-allday" ${allDay ? "checked" : ""}> ${esc(t("allDay"))}</label>
      <div class="row" id="ev-times" ${allDay ? "hidden" : ""}>
        <div class="field grow"><label>${esc(t("startTime"))}</label><input class="input" type="time" step="900" id="ev-start" value="${hhmm(start)}"></div>
        <div class="field grow"><label>${esc(t("endTime"))}</label><input class="input" type="time" step="900" id="ev-end" value="${hhmm(end)}"></div>
      </div>
      <div class="field"><label>${esc(t("eventNote"))}</label><textarea class="input" rows="3" id="ev-note"></textarea></div>
      <div class="row" style="margin-top:18px">
        <button class="btn primary" id="ev-save">${esc(t(item ? "saveEvent" : "addEvent"))}</button>
        <span class="grow"></span>
        ${item ? `<button type="button" class="btn" id="ev-remove" style="color:var(--due)">${esc(t("removeEvent"))}</button>` : ""}
      </div>
    </form>`;
  $("#drawer").hidden = false;
  $("#ev-title").focus();
  // The end follows the start, keeping the duration; "until" never falls before the day.
  let length = end - start;
  $("#ev-start").addEventListener("change", (e) => { if (e.target.value) $("#ev-end").value = hhmm(minutes(e.target.value) + length); });
  $("#ev-end").addEventListener("change", (e) => { if (e.target.value && $("#ev-start").value) length = Math.max(15, minutes(e.target.value) - minutes($("#ev-start").value)); });
  $("#ev-date").addEventListener("change", (e) => { if ($("#ev-until").value < e.target.value) $("#ev-until").value = e.target.value; });
  $("#ev-allday").addEventListener("change", (e) => { $("#ev-times").hidden = e.target.checked; $("#ev-until-f").hidden = !e.target.checked; });
  $("#ev-remove")?.addEventListener("click", () => { closeDrawer(); removeAgendaItem(item); });
  $("#ev-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const btn = $("#ev-save"); btn.disabled = true;
    const whole = $("#ev-allday").checked;
    const d = $("#ev-date").value, u = $("#ev-until").value;
    const payload = {
      date: whole && u > d ? `${d} - ${u}` : d,
      time: whole ? "" : `${$("#ev-start").value}-${$("#ev-end").value}`,
      title: $("#ev-title").value, description: $("#ev-note").value,
    };
    try {
      if (item) {
        await api.job("event_update", { ...payload, source: item.source, id: item.id });
        toast(t("eventSaved"), "ok");
      } else {
        const r = await api.job("event", { ...payload, apply: true });
        toast(t(r.local ? "eventAddedLocal" : "eventAdded"), "ok");
      }
      closeDrawer();
      dispatchEvent(new Event("sb:changed"));
    } catch (err) { toast(err.message, "err"); btn.disabled = false; }
  });
}

// Remove one agenda item: an event (Google or local) or a planned work session.
async function removeAgendaItem(item) {
  if (item.kind !== "session" && !confirm(t("confirmRemoveEvent", { t: item.title }))) return;
  try {
    const r = await api.job("event_delete", { kind: item.kind, id: item.id, source: item.source || "", start: item.start });
    const restore = r.backup ? { label: t("undo"), run: async () => { await api.job("calendar_restore", { file: r.backup }); dispatchEvent(new Event("sb:changed")); } } : null;
    toast(t("eventRemoved"), "ok", restore);
  } catch (err) { toast(err.message, "err"); }
  dispatchEvent(new Event("sb:changed"));
}

async function openPlan() {
  $("#drawer-body").innerHTML = `<h2 class="drawer-title">${esc(t("planWeek"))}</h2><p class="sub">${esc(t("planHint"))}</p><div id="plan-body"><span class="spin"></span></div>`;
  $("#drawer").hidden = false;
  try {
    const r = await api.job("plan", {});
    // One row per change: "+" a new session, "-" a cancelled one, "⚠" not enough time, "ℹ" a note.
    const rows = r.text.split("\n").map((l) => l.trim()).filter(Boolean).map((l) => {
      const sign = l[0], text = l.slice(1).trim().replace(/^#\d+\s+/, "").replace(/\s*\(#\d+\)$/, "").replace(/\s+-\s+set real ones with .*$/, "");
      const cls = { "+": "add", "-": "cut", "⚠": "warn", "ℹ": "info", "!": "warn" }[sign] || "info";
      return `<li class="${cls}"><span class="sign">${esc(sign)}</span><span>${esc(text)}</span></li>`;
    });
    $("#plan-body").innerHTML = !rows.length ? `<p>${esc(t("planNothing"))}</p>`
      : `<ul class="plan-list">${rows.join("")}</ul><div class="row" style="margin-top:16px"><button class="btn primary" id="plan-apply">${esc(t("applyPlan"))}</button></div>`;
    $("#plan-apply")?.addEventListener("click", async (e) => {
      e.currentTarget.disabled = true;
      try {
        await api.job("plan", { apply: true, version: r.version });
        toast(t("planApplied"), "ok", { label: t("undo"), run: () => undoLast("sessions_planned") });
        closeDrawer();
      } catch (err) { toast(err.message, "err"); }
      dispatchEvent(new Event("sb:changed"));
    });
  } catch (err) { $("#plan-body").innerHTML = `<p style="color:var(--due)">${esc(err.message)}</p>`; }
}
