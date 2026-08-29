// Injected by Ember's viewer proxy into every HTML page it serves.
//
// The page lives on a different origin from the Ember window, so the app
// cannot see where a tab is or what was clicked. This script tells it, by
// postMessage, and applies the dark rendering. It runs first on the page
// and keeps its own references, because archived sites (zimit) ship code
// that replaces `window.parent` and friends.
(function () {
  "use strict";

  var host = window.parent;
  // Only the page shown directly in a tab reports. Pages framed inside an
  // article, and pages opened outside Ember, stay silent.
  if (host === window || host !== window.top) return;
  if (window.__emberBridge) return;
  window.__emberBridge = true;

  var send = host.postMessage.bind(host);
  function post(message) {
    message.source = "ember-bridge";
    try {
      send(message, "*");
    } catch (error) {
      // The host went away; nothing to tell.
    }
  }

  // --- dark rendering --------------------------------------------------------

  var DARK_KEY = "ember.dark";
  // Invert the page, then invert media back so pictures keep their colours.
  var DARK_CSS =
    "html{filter:invert(1) hue-rotate(180deg);background-color:#fff !important}" +
    "img,picture,video,canvas,iframe,embed,object,svg image{filter:invert(1) hue-rotate(180deg)}" +
    "picture img{filter:none}";
  var darkStyle = null;

  function applyDark(dark) {
    if (dark && !darkStyle) {
      darkStyle = document.createElement("style");
      darkStyle.setAttribute("data-ember", "dark");
      darkStyle.textContent = DARK_CSS;
      (document.head || document.documentElement).appendChild(darkStyle);
    } else if (!dark && darkStyle) {
      darkStyle.remove();
      darkStyle = null;
    }
  }

  // The choice is kept in this origin's storage so a page is dark from its
  // first paint, before the app has had a chance to say so.
  try {
    applyDark(localStorage.getItem(DARK_KEY) === "1");
  } catch (error) {
    // Storage unavailable: the app's message below still applies it.
  }

  // --- where the tab is ------------------------------------------------------

  var lastReport = "";
  function report() {
    var title = document.title || "";
    var key = location.href + "\n" + title;
    if (key === lastReport) return;
    lastReport = key;
    post({
      type: "location",
      url: location.href,
      title: title,
      // Placeholder pages from the proxy itself, e.g. "starting…".
      transient: !!document.querySelector('meta[name="ember-transient"]'),
    });
  }

  document.addEventListener("DOMContentLoaded", function () {
    report();
    // Some pages set their title late, from script.
    if (document.head && window.MutationObserver) {
      new MutationObserver(report).observe(document.head, {
        childList: true,
        subtree: true,
        characterData: true,
      });
    }
  });
  window.addEventListener("load", report);
  window.addEventListener("pageshow", report);
  window.addEventListener("hashchange", report);
  window.addEventListener("popstate", report);
  if (document.readyState !== "loading") report();

  // --- links -----------------------------------------------------------------

  function onClick(event) {
    if (event.defaultPrevented) return;
    if (event.button !== 0 && event.button !== 1) return;
    var target = event.target;
    var link = target && target.closest ? target.closest("a[href], area[href]") : null;
    if (!link) return;

    var raw = link.getAttribute("href");
    if (!raw || raw.charAt(0) === "#") return;
    var url;
    try {
      url = new URL(raw, document.baseURI);
    } catch (error) {
      return;
    }
    if (url.protocol === "javascript:") return;

    // Anything outside the archive server is the live internet. Ember never
    // loads it; the app asks before handing it to the system browser.
    if (url.origin !== location.origin) {
      event.preventDefault();
      post({ type: "external", url: url.href });
      return;
    }
    if (/\.pdf$/i.test(url.pathname)) {
      event.preventDefault();
      post({ type: "pdf", url: url.href, title: (link.textContent || "").trim() });
      return;
    }
    var newTab =
      event.button === 1 ||
      event.ctrlKey ||
      event.metaKey ||
      event.shiftKey ||
      link.getAttribute("target") === "_blank";
    if (newTab) {
      event.preventDefault();
      post({ type: "open-tab", url: url.href });
    }
  }
  document.addEventListener("click", onClick, true);
  document.addEventListener("auxclick", onClick, true);

  // Pop-ups become tabs.
  window.open = function (url) {
    try {
      post({ type: "open-tab", url: new URL(String(url || ""), document.baseURI).href });
    } catch (error) {
      // Not a usable address.
    }
    return null;
  };

  // --- from the app ----------------------------------------------------------

  window.addEventListener("message", function (event) {
    if (event.source !== host) return;
    var data = event.data;
    if (!data || data.target !== "ember-bridge") return;
    if (data.type === "theme") {
      var dark = !!data.dark;
      try {
        localStorage.setItem(DARK_KEY, dark ? "1" : "0");
      } catch (error) {
        // Applies to this page only, then.
      }
      applyDark(dark);
    } else if (data.type === "reload") {
      location.reload();
    } else if (data.type === "report") {
      lastReport = "";
      report();
    }
  });
})();
