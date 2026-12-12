// Cookie consent, using Google Consent Mode v2 in its "basic" form:
// - Every page tells Google's tags that consent is denied by default.
// - Google Tag Manager (and the Google Analytics it runs) only loads after the visitor
//   clicks Accept, and the consent state is updated to granted first.
// - Declining, or not answering, loads nothing from Google.
// The choice is remembered in this browser; "Cookie settings" links reopen the banner.
(function () {
  var KEY = "edgelink-analytics"; // "granted" or "denied"
  var GTM_ID = "GTM-5Q5KT27B";
  var loaded = false;
  window.dataLayer = window.dataLayer || [];
  function gtag() { window.dataLayer.push(arguments); }

  // Consent Mode defaults: everything denied until the visitor accepts.
  gtag("consent", "default", {
    ad_storage: "denied",
    ad_user_data: "denied",
    ad_personalization: "denied",
    analytics_storage: "denied"
  });
  // We only ask about analytics, so advertising stays denied even after Accept.
  function grantAnalytics() {
    gtag("consent", "update", { analytics_storage: "granted" });
  }

  function choice() {
    try { return localStorage.getItem(KEY); } catch (e) { return null; }
  }
  function remember(value) {
    try { localStorage.setItem(KEY, value); } catch (e) {}
  }

  function loadTagManager() {
    if (loaded) return;
    loaded = true;
    window.dataLayer.push({ "gtm.start": new Date().getTime(), event: "gtm.js" });
    var s = document.createElement("script");
    s.async = true;
    s.src = "https://www.googletagmanager.com/gtm.js?id=" + GTM_ID;
    document.head.appendChild(s);
  }

  // Remove Google Analytics cookies (on this host and its parent domains).
  function clearAnalyticsCookies() {
    var parts = location.hostname.split(".");
    var domains = [""];
    for (var i = 0; i < parts.length - 1; i++) domains.push("; domain=." + parts.slice(i).join("."));
    document.cookie.split(";").forEach(function (c) {
      var name = c.split("=")[0].trim();
      if (/^(_ga|_gid|_gat)/.test(name)) {
        domains.forEach(function (d) {
          document.cookie = name + "=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/" + d;
        });
      }
    });
  }

  var banner;
  function hide() {
    if (banner) banner.hidden = true;
  }
  function show() {
    if (!banner) {
      banner = document.createElement("div");
      banner.className = "cookie-banner";
      banner.setAttribute("role", "dialog");
      banner.setAttribute("aria-label", "Cookies");
      banner.innerHTML =
        '<p><b>Cookies for counting visits</b>' +
        "We'd like to use Google Analytics to count visits and downloads. It sets cookies and only starts if you accept. " +
        '<a href="privacy.html#this-website">Details</a></p>' +
        '<div class="cookie-actions">' +
        '<button type="button" class="btn btn-outline" data-choice="denied">Decline</button>' +
        '<button type="button" class="btn btn-primary" data-choice="granted">Accept</button>' +
        "</div>";
      banner.addEventListener("click", function (e) {
        var btn = e.target.closest("[data-choice]");
        if (!btn) return;
        var value = btn.getAttribute("data-choice");
        var before = choice();
        remember(value);
        hide();
        if (value === "granted") {
          grantAnalytics();
          loadTagManager();
        } else if (loaded || before === "granted") {
          // Already running on this page: remove its cookies and reload without it.
          clearAnalyticsCookies();
          location.reload();
        }
      });
      document.body.appendChild(banner);
    }
    banner.hidden = false;
  }

  if (choice() === "granted") {
    grantAnalytics();
    loadTagManager();
  }

  function ready() {
    if (!choice()) show();
    document.querySelectorAll("[data-cookie-settings]").forEach(function (a) {
      a.addEventListener("click", function (e) {
        e.preventDefault();
        show();
      });
    });
  }
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", ready);
  else ready();
})();
