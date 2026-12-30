// The course's side of SCORM 1.2: find the LMS, say hello, report the result, sign off.
var lms = (function find(win) {
  for (var i = 0; i < 10 && !win.API && win.parent !== win; i++) win = win.parent;
  return win.API;
})(window);
var connected = !!lms && lms.LMSInitialize("") === "true";
if (connected) lms.LMSSetValue("cmi.core.lesson_status", "incomplete");

function finish(status, score) {
  if (!connected) return;
  connected = false;
  if (score !== undefined) {
    lms.LMSSetValue("cmi.core.score.min", "0");
    lms.LMSSetValue("cmi.core.score.max", "100");
    lms.LMSSetValue("cmi.core.score.raw", String(score));
  }
  if (status) lms.LMSSetValue("cmi.core.lesson_status", status);
  lms.LMSCommit("");
  lms.LMSFinish("");
}

function say(text) {
  document.getElementById("message").textContent = text;
}

// Closed before the end: sign off, and leave the lesson incomplete.
window.addEventListener("pagehide", function () {
  finish();
});
