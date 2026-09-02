// Injected by Ember's viewer proxy into every HTML page it serves.
//
// The page lives on a different origin from the Ember window, so the app
// cannot see where a tab is or what was clicked. This script tells it, by
// postMessage, and darkens pages that have no dark design of their own. It runs first on the page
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

  // Archived sites replay through a script that rewrites what a page sees
  // of itself: `document.baseURI` and link attributes then describe the
  // original website, not the copy in the archive. These are the browser's
  // own versions, taken before that script runs, so links can be told apart
  // by where they really lead.
  var nativeGetAttribute = Element.prototype.getAttribute;
  var baseUriDescriptor = Object.getOwnPropertyDescriptor(Node.prototype, "baseURI");
  function realBase() {
    try {
      if (baseUriDescriptor && baseUriDescriptor.get) {
        return baseUriDescriptor.get.call(document);
      }
    } catch (error) {
      // Fall through to the address, which cannot be rewritten.
    }
    return location.href;
  }
  function realAttribute(element, name) {
    return nativeGetAttribute.call(element, name);
  }

  function post(message) {
    message.source = "ember-bridge";
    try {
      send(message, "*");
    } catch (error) {
      // The host went away; nothing to tell.
    }
  }

  // --- dark rendering --------------------------------------------------------
  //
  // In dark mode the app tells the page, through the iframe's colour scheme,
  // that dark is preferred. Pages with a dark design of their own (recent
  // Wikipedia archives) then use it and are left alone. Pages that stay
  // light are inverted here, with media inverted back so pictures keep
  // their colours.

  var DARK_CSS =
    "html{filter:invert(1) hue-rotate(180deg);background-color:#fff !important}" +
    "img,picture,video,canvas,iframe,embed,object,svg image{filter:invert(1) hue-rotate(180deg)}" +
    "picture img{filter:none}";
  var darkStyle = null;
  // The proxy writes the current setting in front of this script, so it is
  // known before the page is first painted.
  var wantDark = window.__emberDark === true;

  /** Brightness of a CSS colour from 0 (black) to 1, or null if transparent. */
  function brightness(color) {
    var match = /rgba?\(([^)]+)\)/.exec(color || "");
    if (!match) return null;
    var parts = match[1].split(/[\s,\/]+/).filter(Boolean).map(parseFloat);
    if (parts.length >= 4 && parts[3] === 0) return null;
    return (0.299 * parts[0] + 0.587 * parts[1] + 0.114 * parts[2]) / 255;
  }

  /** Whether the page, left to itself, already has a dark background. */
  function pageIsDark() {
    if (darkStyle) darkStyle.disabled = true;
    var found = null;
    try {
      var nodes = [document.body, document.documentElement];
      for (var i = 0; i < nodes.length && found === null; i++) {
        if (nodes[i]) found = brightness(getComputedStyle(nodes[i]).backgroundColor);
      }
    } catch (error) {
      // Treated as a light page.
    }
    if (darkStyle) darkStyle.disabled = false;
    return found !== null && found < 0.4;
  }

  function refreshDark() {
    var invert = wantDark && !pageIsDark();
    if (invert && !darkStyle) {
      darkStyle = document.createElement("style");
      darkStyle.setAttribute("data-ember", "dark");
      darkStyle.textContent = DARK_CSS;
      (document.head || document.documentElement).appendChild(darkStyle);
    } else if (!invert && darkStyle) {
      darkStyle.remove();
      darkStyle = null;
    }
  }

  // Decide now, so a page without a dark design never flashes white, and
  // again whenever what the page looks like can have changed: its style
  // sheets arriving (which happens before it is painted), its body
  // appearing, and the preferred scheme switching.
  refreshDark();
  document.addEventListener(
    "load",
    function (event) {
      var tag = event.target && event.target.tagName;
      if (tag === "LINK" || tag === "STYLE") refreshDark();
    },
    true
  );
  document.addEventListener("DOMContentLoaded", refreshDark);
  window.addEventListener("load", refreshDark);
  if (window.MutationObserver && !document.body) {
    var bodyWatcher = new MutationObserver(function () {
      if (document.body) {
        bodyWatcher.disconnect();
        refreshDark();
      }
    });
    bodyWatcher.observe(document.documentElement, { childList: true });
  }
  try {
    window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", refreshDark);
  } catch (error) {
    // Older engines: the checks above still run.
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
      // The proxy's stand-in for a PDF the tab navigated to.
      pdf: !!document.querySelector('meta[name="ember-pdf"]'),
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

    var raw = realAttribute(link, "href");
    if (!raw || raw.charAt(0) === "#") return;
    var url;
    try {
      url = new URL(raw, realBase());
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
    // Middle click and Ctrl+click open a tab behind the current one, the
    // way browsers do; Shift+click and target="_blank" switch to it.
    var background = event.button === 1 || event.ctrlKey || event.metaKey;
    if (background || event.shiftKey || realAttribute(link, "target") === "_blank") {
      event.preventDefault();
      post({ type: "open-tab", url: url.href, background: background });
    }
  }
  document.addEventListener("click", onClick, true);
  document.addEventListener("auxclick", onClick, true);

  // Pop-ups become tabs.
  window.open = function (url) {
    try {
      post({
        type: "open-tab",
        url: new URL(String(url || ""), realBase()).href,
        background: false,
      });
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
      wantDark = !!data.dark;
      refreshDark();
    } else if (data.type === "reload") {
      location.reload();
    } else if (data.type === "report") {
      lastReport = "";
      report();
    }
  });
})();
