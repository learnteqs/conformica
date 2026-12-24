// Suggests the download for the visitor's system. It runs only in the browser: it reads
// what the browser says about the system, sends nothing and stores nothing. Without it,
// or on a phone, tablet or unknown system, all three downloads show equally.
(function (root) {
  "use strict";

  // "windows", "mac", "linux", "mobile" or "unknown". A browser can't tell an
  // Apple-chip Mac from an Intel one, which is fine: the Mac download runs on both.
  function detectOS(nav) {
    nav = nav || {};
    var ua = nav.userAgent || "";
    var platform = (nav.userAgentData && nav.userAgentData.platform) || nav.platform || "";
    if (/iPhone|iPad|iPod|Android/i.test(ua) || /^(Android|iOS)$/i.test(platform)) return "mobile";
    if (/CrOS/.test(ua) || /^Chrome OS$/i.test(platform)) return "unknown";
    if (/^Mac/i.test(platform) || /Macintosh/.test(ua)) {
      // An iPad asks for the desktop site by calling itself a Mac; it has a touch screen.
      return (nav.maxTouchPoints || 0) > 1 ? "mobile" : "mac";
    }
    if (/^Win/i.test(platform) || /Windows/.test(ua)) return "windows";
    if (/Linux/i.test(platform) || /Linux|X11/.test(ua)) return "linux";
    return "unknown";
  }

  var NAMES = { windows: "Windows", mac: "Mac", linux: "Linux" };

  function apply(doc, os) {
    if (os === "mobile") {
      var note = doc.getElementById("download-mobile");
      if (note) note.hidden = false;
      return;
    }
    var card = doc.querySelector('.download[data-os="' + os + '"]');
    if (!card) return;
    card.classList.add("download--suggested");
    var label = card.querySelector(".download__suggested");
    if (label) label.hidden = false;
    card.parentNode.insertBefore(card, card.parentNode.firstElementChild);
    var buttons = doc.querySelectorAll(".download__btn");
    for (var i = 0; i < buttons.length; i++) {
      if (!card.contains(buttons[i])) {
        buttons[i].classList.remove("btn--primary");
        buttons[i].classList.add("btn--ghost");
      }
    }
    var hero = doc.getElementById("hero-download");
    var link = card.querySelector(".download__btn");
    if (hero && link) {
      hero.href = link.href;
      hero.textContent = "Download for " + NAMES[os];
    }
  }

  root.conformicaDownload = { detectOS: detectOS, apply: apply };
  if (typeof document !== "undefined" && typeof navigator !== "undefined") {
    apply(document, detectOS(navigator));
  }
})(this);
