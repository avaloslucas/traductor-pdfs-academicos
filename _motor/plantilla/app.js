/* =====================================================================
   Arritmología y Electrofisiología Clínica (Zipes / Braunwald, 3.ª ed.)
   Interactividad: Barra lateral ocultable/desplegable con acordeón y filtro,
   buscador con filtros por categoría, temas clínicos, lightbox con zoom,
   resaltador/subrayador + notas (localStorage + JSON) y tooltips bilingües
   ES/EN de abreviaturas médicas (cero costo de carga inicial).
   ===================================================================== */

(function () {
  "use strict";

  const body = document.body;
  const htmlEl = document.documentElement;
  const progressBar = document.getElementById("progress-bar");
  const btnTop = document.getElementById("btn-back-top");
  const crumbEl = document.getElementById("brand-crumb");

  function safeGetStorage(key) {
    try {
      return localStorage.getItem(key);
    } catch (_) {
      return null;
    }
  }
  function safeSetStorage(key, value) {
    try {
      localStorage.setItem(key, value);
    } catch (_) {}
  }
  function safeRemoveStorage(key) {
    try {
      localStorage.removeItem(key);
    } catch (_) {}
  }

  // ---------- Theme Switcher (12 temas editoriales + selector desplegable) ----------
  const bookSlug = (body && body.dataset && body.dataset.bookSlug) ? body.dataset.bookSlug.replace(/[^a-z0-9_-]/gi, "_") : "zipes";
  const defaultCrumb = (body && body.dataset && body.dataset.defaultCrumb) || ("Edición HTML · " + (document.querySelectorAll("article.articulo-medico").length || 1) + " capítulos");
  const themes = ["light", "sepia", "ivory", "nyt", "esc", "aha", "hrs", "sage", "contrast", "dark", "nord", "oled"];
  const themeLabels = {
    light: "Clásico",
    sepia: "Bolsillo",
    ivory: "Literaria",
    nyt: "NYT",
    esc: "Oxford",
    aha: "Economist",
    hrs: "Nature",
    sage: "Biblioteca",
    contrast: "Tinta AAA",
    dark: "Nocturna",
    nord: "Nórdico",
    oled: "OLED",
  };
  const defaultTheme = (body && body.dataset && body.dataset.defaultTheme && themes.includes(body.dataset.defaultTheme))
    ? body.dataset.defaultTheme
    : "light";
  let curTheme = safeGetStorage(bookSlug + "_theme") || defaultTheme;
  if (!themes.includes(curTheme)) curTheme = defaultTheme;

  const themePicker = document.getElementById("theme-picker");
  const themeMenu = document.getElementById("theme-menu");
  const btnTheme = document.getElementById("btn-theme");

  function applyTheme(t, persist) {
    if (!themes.includes(t)) t = "light";
    curTheme = t;
    if (t === "light") htmlEl.removeAttribute("data-theme");
    else htmlEl.setAttribute("data-theme", t);
    if (btnTheme) {
      const lbl = btnTheme.querySelector(".theme-lbl");
      if (lbl) lbl.textContent = themeLabels[t] || t;
      btnTheme.title = "Tema de lectura: " + (themeLabels[t] || t);
    }
    if (themeMenu) {
      themeMenu.querySelectorAll(".theme-option").forEach((opt) => {
        opt.classList.toggle("active", opt.dataset.themeOpt === t);
      });
    }
    if (persist) safeSetStorage(bookSlug + "_theme", t);
  }
  applyTheme(curTheme, false);

  if (btnTheme) {
    if (themePicker && themeMenu) {
      btnTheme.addEventListener("click", (e) => {
        e.stopPropagation();
        const open = themePicker.classList.toggle("open");
        btnTheme.setAttribute("aria-expanded", String(open));
      });
      themeMenu.querySelectorAll(".theme-option").forEach((opt) => {
        opt.addEventListener("click", (e) => {
          e.stopPropagation();
          applyTheme(opt.dataset.themeOpt || "light", true);
          themePicker.classList.remove("open");
          btnTheme.setAttribute("aria-expanded", "false");
        });
      });
      document.addEventListener("click", (e) => {
        if (!themePicker.contains(e.target)) {
          themePicker.classList.remove("open");
          btnTheme.setAttribute("aria-expanded", "false");
        }
      });
    } else {
      btnTheme.addEventListener("click", () => {
        const next = themes[(themes.indexOf(curTheme) + 1) % themes.length];
        applyTheme(next, true);
      });
    }
  }

  // ---------- Sidebar Hide / Show (persisted) ----------
  const btnSidebar = document.getElementById("btn-toggle-sidebar");
  const btnCloseSidebar = document.getElementById("btn-close-sidebar");
  const btnReopenSidebar = document.getElementById("btn-reopen-sidebar");
  const sidebarBackdrop = document.getElementById("sidebar-backdrop");

  function syncSidebarAria() {
    if (!btnSidebar) return;
    const isMobile = window.innerWidth <= 1020;
    const isOpen = isMobile
      ? body.classList.contains("sidebar-mobile-open")
      : !body.classList.contains("sidebar-closed");
    btnSidebar.setAttribute("aria-expanded", String(isOpen));
  }

  function setSidebarOpen(open) {
    captureReadingAnchor();
    if (window.innerWidth <= 1020) {
      body.classList.toggle("sidebar-mobile-open", open);
    } else {
      body.classList.toggle("sidebar-closed", !open);
      safeSetStorage(bookSlug + "_sidebar_open", open ? "1" : "0");
    }
    syncSidebarAria();
    if (window.innerWidth > 1020) scheduleAnchorRestore();
  }

  function toggleSidebar() {
    if (window.innerWidth <= 1020) {
      setSidebarOpen(!body.classList.contains("sidebar-mobile-open"));
    } else {
      setSidebarOpen(body.classList.contains("sidebar-closed"));
    }
  }

  if (window.innerWidth > 1020 && safeGetStorage(bookSlug + "_sidebar_open") === "0") {
    body.classList.add("sidebar-closed");
  }
  syncSidebarAria();

  if (btnSidebar) btnSidebar.addEventListener("click", toggleSidebar);
  if (btnCloseSidebar) btnCloseSidebar.addEventListener("click", () => setSidebarOpen(false));
  if (btnReopenSidebar) btnReopenSidebar.addEventListener("click", () => setSidebarOpen(true));
  if (sidebarBackdrop) sidebarBackdrop.addEventListener("click", () => setSidebarOpen(false));
  // ---------- Reading Position Anchor (keeps spot on zoom / resize / sidebar toggle) ----------
  const ANCHOR_SELECTOR = "p, li, h1, h2, h3, h4, figcaption, tr, blockquote, .caja-indispensable, .actualizacion-guias, .cap-header, .portada-libro";
  const mainShellEl = document.querySelector("main.main-shell");
  let readingAnchor = null;
  let isRestoringAnchor = false;
  let anchorUnlockTimer = null;
  let anchorSettleTimer = null;
  let lastInnerW = window.innerWidth;
  let lastDpr = window.devicePixelRatio || 1;

  function getAnchorProbeX() {
    if (mainShellEl) {
      const r = mainShellEl.getBoundingClientRect();
      const left = Math.max(0, r.left);
      const right = Math.min(window.innerWidth, r.right);
      if (right - left > 40) return Math.round(left + (right - left) / 2);
    }
    return Math.round(window.innerWidth / 2);
  }

  function findReadingBlockAt(x, y) {
    const probes = [y, y + 24, y + 56, y + 96];
    for (let i = 0; i < probes.length; i++) {
      const py = Math.min(window.innerHeight - 10, probes[i]);
      const hit = document.elementFromPoint(x, py);
      if (!hit || (mainShellEl && !mainShellEl.contains(hit))) continue;
      const blk = hit.closest(ANCHOR_SELECTOR);
      if (blk && (!mainShellEl || mainShellEl.contains(blk))) {
        return { el: blk, probeY: py };
      }
    }
    return null;
  }

  function captureReadingAnchor() {
    if (isRestoringAnchor || body.classList.contains("lightbox-open")) return;
    if (window.scrollY < 10) {
      readingAnchor = { atTop: true };
      return;
    }
    const baseLine = 92;
    const found = findReadingBlockAt(getAnchorProbeX(), baseLine);
    if (!found) return;
    const rect = found.el.getBoundingClientRect();
    const h = Math.max(1, rect.height);
    if (rect.top <= baseLine && rect.bottom >= baseLine) {
      readingAnchor = {
        el: found.el,
        ratio: Math.min(1, Math.max(0, (baseLine - rect.top) / h)),
        lineY: baseLine,
        mode: "ratio",
      };
    } else {
      readingAnchor = {
        el: found.el,
        offset: rect.top - baseLine,
        lineY: baseLine,
        mode: "offset",
      };
    }
  }

  function applyReadingAnchor() {
    if (!readingAnchor) return;
    if (readingAnchor.atTop) {
      window.scrollTo({ top: 0, behavior: "instant" });
      return;
    }
    const el = readingAnchor.el;
    if (!el || !document.body.contains(el)) return;
    const rect = el.getBoundingClientRect();
    let delta = 0;
    if (readingAnchor.mode === "ratio") {
      const targetTop = readingAnchor.lineY - readingAnchor.ratio * rect.height;
      delta = rect.top - targetTop;
    } else {
      const targetTop = readingAnchor.lineY + readingAnchor.offset;
      delta = rect.top - targetTop;
    }
    if (Math.abs(delta) > 1.5) {
      window.scrollTo({ top: Math.max(0, window.scrollY + delta), behavior: "instant" });
    }
  }

  function scheduleAnchorRestore() {
    if (!readingAnchor || body.classList.contains("lightbox-open")) return;
    // Skip active pinch-zoom inside mobile/trackpad visualViewport
    if (window.visualViewport && Math.abs(window.visualViewport.scale - 1) > 0.02) return;
    isRestoringAnchor = true;
    clearTimeout(anchorUnlockTimer);
    clearTimeout(anchorSettleTimer);
    applyReadingAnchor();
    window.requestAnimationFrame(() => {
      applyReadingAnchor();
      window.requestAnimationFrame(applyReadingAnchor);
    });
    anchorSettleTimer = setTimeout(() => {
      applyReadingAnchor();
    }, 120);
    anchorUnlockTimer = setTimeout(() => {
      isRestoringAnchor = false;
      captureReadingAnchor();
    }, 260);
  }

  // ---------- Persistent Reading Location (localStorage per book) ----------
  const POS_KEY = bookSlug + "_reading_pos_v1";
  let initialRestoreDone = false;
  let savePosTimer = null;
  let resumeToastEl = null;
  let resumeToastTimer = null;
  let restoreCancelledByUser = false;

  function computeScrollPct() {
    const h = document.documentElement.scrollHeight - window.innerHeight;
    if (h <= 0) return 0;
    return Math.min(100, Math.max(0, (window.scrollY / h) * 100));
  }

  function persistReadingPos() {
    if (!initialRestoreDone || isRestoringAnchor || body.classList.contains("lightbox-open")) return;
    if (window.scrollY < 48) {
      safeRemoveStorage(POS_KEY);
      return;
    }
    captureReadingAnchor();
    const payload = {
      y: Math.round(window.scrollY),
      pct: Math.round(computeScrollPct() * 10) / 10,
      ts: Date.now(),
    };
    const el = readingAnchor && !readingAnchor.atTop ? readingAnchor.el : null;
    if (el && document.body.contains(el)) {
      const art = el.closest("article.articulo-medico");
      if (art && art.id) {
        payload.capId = art.id;
        const cnum = parseInt(art.id.replace("cap-", ""), 10);
        const h1 = art.querySelector("h1")?.textContent.trim() || "";
        payload.capLabel = cnum > 0 ? ("Cap. " + cnum) : (h1.slice(0, 32) || "Lectura");
        const blocks = art.querySelectorAll(ANCHOR_SELECTOR);
        for (let i = 0; i < blocks.length; i++) {
          if (blocks[i] === el) { payload.blockIdx = i; break; }
        }
      } else if (mainShellEl) {
        const blocks = mainShellEl.querySelectorAll(ANCHOR_SELECTOR);
        for (let i = 0; i < blocks.length; i++) {
          if (blocks[i] === el) { payload.blockIdx = i; break; }
        }
      }
      if (el.id) payload.elId = el.id;
      payload.mode = readingAnchor.mode;
      payload.lineY = readingAnchor.lineY;
      if (readingAnchor.mode === "ratio") payload.ratio = Math.round(readingAnchor.ratio * 1000) / 1000;
      else payload.offset = Math.round(readingAnchor.offset);
    }
    safeSetStorage(POS_KEY, JSON.stringify(payload));
  }

  function scheduleSaveReadingPos() {
    if (!initialRestoreDone || isRestoringAnchor) return;
    clearTimeout(savePosTimer);
    savePosTimer = setTimeout(persistReadingPos, 450);
  }

  function hideResumeToast() {
    clearTimeout(resumeToastTimer);
    if (resumeToastEl) {
      resumeToastEl.classList.remove("open");
    }
  }

  function showResumeToast(saved) {
    if (!resumeToastEl) {
      resumeToastEl = document.createElement("div");
      resumeToastEl.className = "resume-toast";
      resumeToastEl.setAttribute("role", "status");
      resumeToastEl.setAttribute("aria-live", "polite");
      body.appendChild(resumeToastEl);
      resumeToastEl.addEventListener("mouseenter", () => clearTimeout(resumeToastTimer));
      resumeToastEl.addEventListener("mouseleave", () => {
        clearTimeout(resumeToastTimer);
        resumeToastTimer = setTimeout(hideResumeToast, 3500);
      });
    }
    const locParts = [];
    if (saved.capLabel) locParts.push(saved.capLabel);
    if (typeof saved.pct === "number" && saved.pct >= 1) locParts.push(Math.round(saved.pct) + "%");
    const label = locParts.length > 0
      ? ("Continuando en " + locParts.join(" · "))
      : "Continuando desde tu última lectura";

    resumeToastEl.innerHTML =
      '<span class="resume-toast-dot" aria-hidden="true"></span>' +
      '<span class="resume-toast-text">' + escapeHtml(label) + '</span>' +
      '<button type="button" class="resume-toast-action" id="resume-go-top">Ir al inicio</button>' +
      '<button type="button" class="resume-toast-close" id="resume-close" aria-label="Cerrar aviso">×</button>';

    const goTopBtn = resumeToastEl.querySelector("#resume-go-top");
    const closeBtn = resumeToastEl.querySelector("#resume-close");
    if (goTopBtn) {
      goTopBtn.addEventListener("click", () => {
        restoreCancelledByUser = true;
        hideResumeToast();
        safeRemoveStorage(POS_KEY);
        readingAnchor = { atTop: true };
        window.scrollTo({ top: 0, behavior: "smooth" });
      });
    }
    if (closeBtn) closeBtn.addEventListener("click", hideResumeToast);

    window.requestAnimationFrame(() => resumeToastEl && resumeToastEl.classList.add("open"));
    clearTimeout(resumeToastTimer);
    resumeToastTimer = setTimeout(hideResumeToast, 7000);
  }

  function resolveSavedElement(saved) {
    if (saved.elId) {
      const byId = document.getElementById(saved.elId);
      if (byId) return byId;
    }
    if (saved.capId && Number.isInteger(saved.blockIdx) && saved.blockIdx >= 0) {
      const art = document.getElementById(saved.capId);
      if (art) {
        const blocks = art.querySelectorAll(ANCHOR_SELECTOR);
        if (saved.blockIdx < blocks.length) return blocks[saved.blockIdx];
        return art;
      }
    }
    if (saved.capId) {
      const art = document.getElementById(saved.capId);
      if (art) return art;
    }
    if (mainShellEl && Number.isInteger(saved.blockIdx) && saved.blockIdx >= 0) {
      const blocks = mainShellEl.querySelectorAll(ANCHOR_SELECTOR);
      if (saved.blockIdx < blocks.length) return blocks[saved.blockIdx];
    }
    return null;
  }

  function applySavedReadingPos(saved) {
    if (restoreCancelledByUser) return false;
    const el = resolveSavedElement(saved);
    const lineY = typeof saved.lineY === "number" ? saved.lineY : 92;
    if (el) {
      const rect = el.getBoundingClientRect();
      let targetTop;
      if (saved.mode === "ratio" && typeof saved.ratio === "number") {
        targetTop = window.scrollY + rect.top - lineY + Math.min(1, Math.max(0, saved.ratio)) * rect.height;
      } else if (saved.mode === "offset" && typeof saved.offset === "number") {
        targetTop = window.scrollY + rect.top - lineY - saved.offset;
      } else {
        targetTop = window.scrollY + rect.top - lineY;
      }
      window.scrollTo({ top: Math.max(0, targetTop), behavior: "instant" });
      readingAnchor = saved.mode === "ratio" && typeof saved.ratio === "number"
        ? { el, ratio: Math.min(1, Math.max(0, saved.ratio)), lineY, mode: "ratio" }
        : { el, offset: typeof saved.offset === "number" ? saved.offset : 0, lineY, mode: "offset" };
      return true;
    }
    const maxScroll = Math.max(0, document.documentElement.scrollHeight - window.innerHeight);
    if (typeof saved.pct === "number" && saved.pct > 0 && maxScroll > 0) {
      window.scrollTo({ top: Math.round((saved.pct / 100) * maxScroll), behavior: "instant" });
      return true;
    }
    if (typeof saved.y === "number" && saved.y >= 48) {
      window.scrollTo({ top: Math.min(saved.y, maxScroll || saved.y), behavior: "instant" });
      return true;
    }
    return false;
  }

  function restoreSavedReadingPos() {
    // Respect explicit URL hash navigation (#cap-05, etc.)
    if (window.location.hash && window.location.hash.length > 1) {
      initialRestoreDone = true;
      return;
    }
    const raw = safeGetStorage(POS_KEY);
    if (!raw) {
      initialRestoreDone = true;
      return;
    }
    let saved = null;
    try {
      saved = JSON.parse(raw);
    } catch (_) {
      initialRestoreDone = true;
      return;
    }
    if (!saved || typeof saved !== "object" || ((saved.y || 0) < 48 && !saved.capId && !saved.elId)) {
      initialRestoreDone = true;
      return;
    }

    if ("scrollRestoration" in window.history) {
      try { window.history.scrollRestoration = "manual"; } catch (_) {}
    }

    const cancelOnUserInput = () => {
      restoreCancelledByUser = true;
      isRestoringAnchor = false;
      initialRestoreDone = true;
    };
    window.addEventListener("wheel", cancelOnUserInput, { once: true, passive: true });
    window.addEventListener("touchstart", cancelOnUserInput, { once: true, passive: true });
    window.addEventListener("pointerdown", cancelOnUserInput, { once: true, passive: true });
    window.addEventListener("keydown", cancelOnUserInput, { once: true, passive: true });
    window.addEventListener("hashchange", cancelOnUserInput, { once: true });

    isRestoringAnchor = true;
    const restored = applySavedReadingPos(saved);
    if (restored) {
      showResumeToast(saved);
      window.requestAnimationFrame(() => {
        if (!restoreCancelledByUser) applySavedReadingPos(saved);
        onScrollFrame();
      });
      setTimeout(() => {
        if (!restoreCancelledByUser) applySavedReadingPos(saved);
        isRestoringAnchor = false;
        initialRestoreDone = true;
        captureReadingAnchor();
        onScrollFrame();
      }, 180);
      window.addEventListener("load", () => {
        if (!restoreCancelledByUser) {
          applySavedReadingPos(saved);
          captureReadingAnchor();
          onScrollFrame();
        }
      }, { once: true });
    } else {
      isRestoringAnchor = false;
      initialRestoreDone = true;
    }
  }

  window.addEventListener("resize", () => {
    syncSidebarAria();
    const curW = window.innerWidth;
    const curDpr = window.devicePixelRatio || 1;
    if (curW !== lastInnerW || Math.abs(curDpr - lastDpr) > 0.01) {
      lastInnerW = curW;
      lastDpr = curDpr;
      scheduleAnchorRestore();
    }
  });
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") persistReadingPos();
  });
  window.addEventListener("pagehide", persistReadingPos);
  window.addEventListener("beforeunload", persistReadingPos);
  captureReadingAnchor();

  // ---------- Collapsible Accordion inside Sidebar ----------
  const tocGroups = Array.from(document.querySelectorAll(".toc-group"));
  tocGroups.forEach((grp) => {
    const tgl = grp.querySelector(".toc-toggle");
    if (tgl) {
      tgl.addEventListener("click", (e) => {
        e.preventDefault();
        e.stopPropagation();
        const open = grp.classList.toggle("open");
        tgl.setAttribute("aria-expanded", String(open));
      });
    }
  });

  const btnExpandAll = document.getElementById("btn-toc-expand");
  const btnCollapseAll = document.getElementById("btn-toc-collapse");
  if (btnExpandAll) {
    btnExpandAll.addEventListener("click", () => {
      tocGroups.forEach((g) => {
        g.classList.add("open");
        const t = g.querySelector(".toc-toggle");
        if (t) t.setAttribute("aria-expanded", "true");
      });
    });
  }
  if (btnCollapseAll) {
    btnCollapseAll.addEventListener("click", () => {
      tocGroups.forEach((g) => {
        g.classList.remove("open");
        const t = g.querySelector(".toc-toggle");
        if (t) t.setAttribute("aria-expanded", "false");
      });
    });
  }

  // ---------- Live Sidebar Filter ----------
  const sidebarFilter = document.getElementById("sidebar-filter");
  function norm(s) {
    return (s || "").normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();
  }
  if (sidebarFilter) {
    sidebarFilter.addEventListener("input", () => {
      const q = norm(sidebarFilter.value.trim());
      const topLis = Array.from(document.querySelectorAll(".sidebar .toc-list > li"));
      topLis.forEach((li) => {
        if (!q) {
          li.style.display = "";
          li.querySelectorAll(".toc-sub li").forEach((s) => (s.style.display = ""));
          return;
        }
        const mainText = norm(li.querySelector(":scope > .toc-item-row a, :scope > a")?.textContent || "");
        const subLis = Array.from(li.querySelectorAll(".toc-sub li"));
        let anySub = false;
        subLis.forEach((s) => {
          const hit = norm(s.textContent).includes(q);
          s.style.display = hit || mainText.includes(q) ? "" : "none";
          if (hit) anySub = true;
        });
        const show = mainText.includes(q) || anySub;
        li.style.display = show ? "" : "none";
        if (show && anySub && li.classList.contains("toc-group")) {
          li.classList.add("open");
          const t = li.querySelector(".toc-toggle");
          if (t) t.setAttribute("aria-expanded", "true");
        }
      });
    });
  }

  // ---------- Reading Progress & Back-to-Top (rAF-throttled) ----------
  let scrollTick = false;
  const articles = Array.from(document.querySelectorAll("article.articulo-medico"));
  const articleLinks = new Map();
  articles.forEach((art) => {
    const a = document.querySelector('.sidebar a[href="#' + art.id + '"]');
    if (a) articleLinks.set(art.id, a);
  });
  let lastActiveArtId = "";
  const tocLinks = Array.from(document.querySelectorAll(".sidebar a[href^='#']"));

  function onScrollFrame() {
    scrollTick = false;
    const y = window.scrollY;
    const pct = computeScrollPct();
    if (progressBar) progressBar.style.width = pct.toFixed(1) + "%";
    if (btnTop) btnTop.classList.toggle("visible", y > 420);
    if (!isRestoringAnchor) {
      captureReadingAnchor();
      scheduleSaveReadingPos();
    }

    if (articles.length > 0) {
      let curArt = null;
      const probe = 140;
      for (let i = 0; i < articles.length; i++) {
        const rect = articles[i].getBoundingClientRect();
        if (rect.top <= probe && rect.bottom > probe) {
          curArt = articles[i];
          break;
        }
      }
      if (curArt && curArt.id !== lastActiveArtId) {
        lastActiveArtId = curArt.id;
        tocLinks.forEach((l) => l.classList.remove("active"));
        const link = articleLinks.get(curArt.id);
        if (link) {
          link.classList.add("active");
          const grp = link.closest(".toc-group");
          if (grp && !grp.classList.contains("open")) {
            grp.classList.add("open");
            const t = grp.querySelector(".toc-toggle");
            if (t) t.setAttribute("aria-expanded", "true");
          }
        }
        if (crumbEl) {
          const h1 = curArt.querySelector("h1");
          const num = (curArt.id || "").replace("cap-", "");
          if (h1) crumbEl.textContent = "Cap. " + parseInt(num || "0", 10) + " · " + h1.textContent.trim();
        }
      } else if (!curArt && y < 300 && lastActiveArtId !== "") {
        lastActiveArtId = "";
        if (crumbEl) crumbEl.textContent = defaultCrumb;
      }
    }
  }

  function requestScrollFrame() {
    if (!scrollTick) {
      scrollTick = true;
      window.requestAnimationFrame(onScrollFrame);
    }
  }
  window.addEventListener("scroll", requestScrollFrame, { passive: true });
  if (btnTop) {
    btnTop.addEventListener("click", () => {
      restoreCancelledByUser = true;
      hideResumeToast();
      safeRemoveStorage(POS_KEY);
      window.scrollTo({ top: 0 });
    });
  }

  tocLinks.forEach((a) => {
    a.addEventListener("click", () => {
      if (window.innerWidth <= 1020) setSidebarOpen(false);
    });
  });

  // ---------- Interactive Search with Category Pills ----------
  const searchModal = document.getElementById("search-modal");
  const searchInput = document.getElementById("search-input");
  const searchResults = document.getElementById("search-results");
  const btnSearch = document.getElementById("btn-open-search");
  const btnSearchClose = document.getElementById("btn-close-search");
  const searchPills = Array.from(document.querySelectorAll(".search-pill"));
  let activeSearchType = "ALL";
  let searchDocs = null;

  searchPills.forEach((pill) => {
    pill.addEventListener("click", () => {
      searchPills.forEach((p) => p.classList.remove("active"));
      pill.classList.add("active");
      activeSearchType = pill.dataset.filter || "ALL";
      runSearch(searchInput ? searchInput.value : "");
    });
  });

  function buildSearchIndex() {
    if (searchDocs) return searchDocs;
    const idxData = Array.isArray(window.BOOK_SEARCH_INDEX) && window.BOOK_SEARCH_INDEX.length > 0
      ? window.BOOK_SEARCH_INDEX
      : window.ZIPES_SEARCH_INDEX;
    if (Array.isArray(idxData) && idxData.length > 0) {
      searchDocs = idxData;
      return searchDocs;
    }
    searchDocs = [];
    articles.forEach((art) => {
      const capTitle = art.querySelector("h1")?.textContent.trim() || "Capítulo";
      const nodes = art.querySelectorAll("h2, h3, p, li, figcaption, .perla-clinica, .caja-indispensable li, .actualizacion-guias td");
      nodes.forEach((node, idx) => {
        const text = (node.textContent || "").replace(/\s+/g, " ").trim();
        if (text.length < 18) return;
        let targetId = node.id;
        if (!targetId) {
          const parentWithId = node.closest("[id]");
          targetId = parentWithId ? parentWithId.id : art.id;
        }
        const tag = node.tagName.toLowerCase();
        const type = node.closest(".actualizacion-guias")
          ? "Guías"
          : node.closest("[data-indispensable='true']") || node.querySelector("mark.indispensable")
          ? "Indispensable"
          : tag === "figcaption"
          ? "Figura"
          : tag === "h2" || tag === "h3"
          ? "Sección"
          : "Texto";
        searchDocs.push({
          title: capTitle,
          type,
          text,
          lower: norm(text),
          href: "#" + targetId,
          idx,
        });
      });
    });
    return searchDocs;
  }

  function escapeHtml(s) {
    return (s || "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
  }

  function runSearch(query) {
    if (!searchResults) return;
    const q = (query || "").trim();
    if (q.length < 2 && activeSearchType === "ALL") {
      searchResults.innerHTML = '<div class="search-empty">Escribe al menos 2 caracteres para buscar, o selecciona un filtro rápido.</div>';
      return;
    }
    const tokens = q ? norm(q).split(/\s+/).filter(Boolean) : [];
    const docs = buildSearchIndex();
    const hits = [];
    for (let i = 0; i < docs.length; i++) {
      const d = docs[i];
      if (activeSearchType !== "ALL" && d.type !== activeSearchType) continue;
      const hay = d.lower || norm(d.text);
      let ok = true;
      for (const t of tokens) {
        if (!hay.includes(t)) { ok = false; break; }
      }
      if (ok) {
        hits.push(d);
        if (hits.length >= 70) break;
      }
    }
    if (hits.length === 0) {
      searchResults.innerHTML = '<div class="search-empty">Sin resultados' + (q ? ' para «' + escapeHtml(q) + '»' : '') + '. Prueba con otra palabra o término del libro.</div>';
      return;
    }
    const html = hits.map((h) => {
      const idx = tokens.length ? norm(h.text).indexOf(tokens[0]) : 0;
      const start = Math.max(0, (idx >= 0 ? idx : 0) - 56);
      const end = Math.min(h.text.length, (idx >= 0 ? idx : 0) + 155);
      const rawSlice = (start > 0 ? "…" : "") + h.text.slice(start, end) + (end < h.text.length ? "…" : "");
      let marked = rawSlice;
      if (tokens.length > 0) {
        const accentMap = { a: "[aáàäâ]", e: "[eéèëê]", i: "[iíìïî]", o: "[oóòöô]", u: "[uúùüû]", n: "[nñ]", c: "[cç]" };
        const uniq = [...new Set(tokens)].sort((a, b) => b.length - a.length);
        const pat = uniq
          .map((tok) => tok.split("").map((ch) => accentMap[ch] || ch.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join(""))
          .join("|");
        try {
          marked = rawSlice.replace(new RegExp("(" + pat + ")", "ig"), "\u0001$1\u0002");
        } catch (_) {}
      }
      const snip = escapeHtml(marked).replace(/\u0001/g, "<mark>").replace(/\u0002/g, "</mark>");
      return (
        '<a class="search-item" href="' + h.href + '">' +
        '<div class="search-item-meta"><span class="search-type-tag" data-type="' + escapeHtml(h.type) + '">' + escapeHtml(h.type) + '</span><span>' + escapeHtml(h.title) + '</span></div>' +
        '<div class="search-item-snippet">' + snip + '</div>' +
        '</a>'
      );
    }).join("");
    searchResults.innerHTML = '<div class="search-item-meta" style="padding:4px 12px 8px;">' + hits.length + (hits.length >= 70 ? "+" : "") + ' coincidencias</div>' + html;
    searchResults.querySelectorAll(".search-item").forEach((a) => {
      a.addEventListener("click", closeSearch);
    });
  }

  function openSearch() {
    if (!searchModal) return;
    searchModal.classList.add("open");
    if (searchInput) {
      searchInput.focus();
      searchInput.select();
      runSearch(searchInput.value);
    }
  }
  function closeSearch() {
    if (!searchModal) return;
    searchModal.classList.remove("open");
  }

  if (btnSearch) btnSearch.addEventListener("click", openSearch);
  if (btnSearchClose) btnSearchClose.addEventListener("click", closeSearch);
  if (searchModal) {
    searchModal.addEventListener("click", (e) => { if (e.target === searchModal) closeSearch(); });
  }
  if (searchInput) {
    let tmr = null;
    searchInput.addEventListener("input", () => {
      clearTimeout(tmr);
      tmr = setTimeout(() => runSearch(searchInput.value), 120);
    });
  }

  // ---------- Lightbox with Zoom + Wheel ----------
  const lb = document.getElementById("lightbox");
  const lbImg = document.getElementById("lightbox-img");
  const lbCap = document.getElementById("lightbox-caption");
  const lbZoomIn = document.getElementById("lb-zoom-in");
  const lbZoomOut = document.getElementById("lb-zoom-out");
  const lbZoomReset = document.getElementById("lb-zoom-reset");
  const lbClose = document.getElementById("lb-close");
  let lbScale = 1;

  function applyZoom() {
    if (!lbImg) return;
    if (lbScale === 1) {
      lbImg.style.width = "auto";
      lbImg.style.maxWidth = "94vw";
      lbImg.style.maxHeight = "76vh";
    } else {
      const natW = lbImg.naturalWidth || 800;
      const targetW = Math.min(Math.round(natW * lbScale), Math.round(window.innerWidth * 3.5));
      lbImg.style.maxWidth = "none";
      lbImg.style.maxHeight = "none";
      lbImg.style.width = targetW + "px";
    }
    if (lbZoomReset) lbZoomReset.textContent = Math.round(lbScale * 100) + "%";
  }

  function openLightbox(src, caption) {
    if (!lb || !lbImg) return;
    captureReadingAnchor();
    lbImg.src = src;
    if (lbCap) lbCap.textContent = caption || "";
    lbScale = 1;
    applyZoom();
    lb.classList.add("open");
    body.classList.add("lightbox-open");
  }
  function closeLightbox() {
    if (!lb) return;
    lb.classList.remove("open");
    body.classList.remove("lightbox-open");
    scheduleAnchorRestore();
  }

  document.addEventListener("click", (e) => {
    const img = e.target.closest(".fig-medica img, .portada-cover-img");
    if (img) {
      const cap = img.closest("figure")?.querySelector("figcaption")?.textContent.trim() || img.alt || "";
      openLightbox(img.src, cap);
    }
  });

  if (lbZoomIn) lbZoomIn.addEventListener("click", () => { lbScale = Math.min(4, lbScale + 0.5); applyZoom(); });
  if (lbZoomOut) lbZoomOut.addEventListener("click", () => { lbScale = Math.max(0.5, lbScale - 0.5); applyZoom(); });
  if (lbZoomReset) lbZoomReset.addEventListener("click", () => { lbScale = 1; applyZoom(); });
  if (lbClose) lbClose.addEventListener("click", closeLightbox);
  if (lb) {
    lb.addEventListener("click", (e) => { if (e.target === lb) closeLightbox(); });
    lb.addEventListener("wheel", (e) => {
      if (!lb.classList.contains("open") || (!e.ctrlKey && !e.metaKey)) return;
      e.preventDefault();
      lbScale = Math.min(4, Math.max(0.5, lbScale + (e.deltaY < 0 ? 0.25 : -0.25)));
      applyZoom();
    }, { passive: false });
  }

  // =====================================================================
  // RESALTADOR / SUBRAYADOR + NOTAS OFFLINE (localStorage + JSON)
  // =====================================================================
  const MARKS_KEY = bookSlug === "zipes" ? "zipes_user_marks_v1" : (bookSlug + "_user_marks_v1");
  let marks = [];
  try {
    const raw = localStorage.getItem(MARKS_KEY);
    marks = raw ? JSON.parse(raw) : [];
    if (!Array.isArray(marks)) marks = [];
  } catch (_) {
    marks = [];
  }

  // Create floating toolbar & panel dynamically (keeps HTML minimal)
  const hlBar = document.createElement("div");
  hlBar.className = "hl-toolbar";
  hlBar.id = "hl-toolbar";
  hlBar.innerHTML =
    '<div class="hl-row">' +
      '<button class="hl-swatch" data-style="hl-yellow" title="Resaltar amarillo" type="button"></button>' +
      '<button class="hl-swatch" data-style="hl-green" title="Resaltar verde" type="button"></button>' +
      '<button class="hl-swatch" data-style="hl-blue" title="Resaltar celeste" type="button"></button>' +
      '<button class="hl-swatch" data-style="hl-pink" title="Resaltar rosa" type="button"></button>' +
      '<span class="hl-sep"></span>' +
      '<button class="hl-ul-btn" data-style="ul-blue" title="Subrayar azul" type="button">U</button>' +
      '<button class="hl-ul-btn" data-style="ul-red" title="Subrayar rojo" type="button">U</button>' +
      '<span class="hl-sep"></span>' +
      '<button class="hl-action-btn" id="hl-btn-note" type="button">Nota</button>' +
      '<button class="hl-action-btn danger" id="hl-btn-del" type="button" style="display:none;">Quitar</button>' +
    '</div>' +
    '<div class="hl-note-box" id="hl-note-box">' +
      '<input type="text" class="hl-note-input" id="hl-note-input" placeholder="Escribir nota breve...">' +
      '<button class="hl-action-btn" id="hl-note-save" type="button">Guardar</button>' +
    '</div>';
  body.appendChild(hlBar);

  const hlBtnNote = hlBar.querySelector("#hl-btn-note");
  const hlBtnDel = hlBar.querySelector("#hl-btn-del");
  const hlNoteBox = hlBar.querySelector("#hl-note-box");
  const hlNoteInput = hlBar.querySelector("#hl-note-input");
  const hlNoteSave = hlBar.querySelector("#hl-note-save");

  let pendingRange = null;
  let editingMarkId = null;

  function saveMarks() {
    try {
      localStorage.setItem(MARKS_KEY, JSON.stringify(marks));
    } catch (_) {}
    updateMarksBadge();
  }

  function updateMarksBadge() {
    const badge = document.getElementById("marks-count");
    if (!badge) return;
    badge.textContent = marks.length > 0 ? String(marks.length) : "";
    badge.dataset.n = String(marks.length);
  }

  function getAnchorContainer(node) {
    let el = node.nodeType === 1 ? node : node.parentElement;
    while (el && el !== body) {
      if (el.id && el.tagName !== "MARK" && !el.classList.contains("user-mark")) {
        return el;
      }
      el = el.parentElement;
    }
    return null;
  }

  function getTextOffsetIn(root, targetNode, targetOffset) {
    const r = document.createRange();
    r.selectNodeContents(root);
    try {
      r.setEnd(targetNode, targetOffset);
      return r.toString().length;
    } catch (_) {
      return -1;
    }
  }

  function unwrapMarkDOM(markId) {
    document.querySelectorAll('.user-mark[data-mid="' + markId + '"]').forEach((span) => {
      const parent = span.parentNode;
      while (span.firstChild) parent.insertBefore(span.firstChild, span);
      parent.removeChild(span);
      parent.normalize();
    });
  }

  function wrapRangeTextNodes(range, markObj) {
    const common = range.commonAncestorContainer;
    const root = common.nodeType === 1 ? common : common.parentNode;
    if (!root) return false;
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
      acceptNode(node) {
        if (!node.nodeValue || !node.nodeValue.trim()) return NodeFilter.FILTER_SKIP;
        if (node.parentElement?.closest("#hl-toolbar, .abbr-tooltip, .modal-overlay, .topbar, .sidebar")) {
          return NodeFilter.FILTER_REJECT;
        }
        return range.intersectsNode(node) ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP;
      },
    });
    const nodes = [];
    let cur;
    while ((cur = walker.nextNode())) nodes.push(cur);
    if (nodes.length === 0) return false;

    const slices = nodes.map((node) => {
      let s = 0;
      let e = node.nodeValue.length;
      if (node === range.startContainer) s = range.startOffset;
      if (node === range.endContainer) e = range.endOffset;
      return { node, s, e };
    });

    slices.forEach(({ node, s, e }) => {
      if (e <= s) return;
      let target = node;
      if (e < target.nodeValue.length) target.splitText(e);
      if (s > 0) target = target.splitText(s);
      const span = document.createElement("span");
      span.className = "user-mark" + (markObj.note ? " has-note" : "");
      span.dataset.mid = markObj.id;
      span.dataset.style = markObj.style;
      if (markObj.note) span.title = markObj.note;
      target.parentNode.insertBefore(span, target);
      span.appendChild(target);
    });
    return true;
  }

  function restoreMarkInDOM(m) {
    const cidEl = document.getElementById(m.cid);
    if (!cidEl) return false;
    if (cidEl.querySelector('.user-mark[data-mid="' + m.id + '"]')) return true;

    const walker = document.createTreeWalker(cidEl, NodeFilter.SHOW_TEXT, null);
    let pos = 0;
    let startNode = null, startOff = 0, endNode = null, endOff = 0;
    let node;
    while ((node = walker.nextNode())) {
      const len = node.nodeValue.length;
      if (startNode === null && m.start >= pos && m.start <= pos + len) {
        startNode = node;
        startOff = m.start - pos;
      }
      if (endNode === null && m.end >= pos && m.end <= pos + len) {
        endNode = node;
        endOff = m.end - pos;
        break;
      }
      pos += len;
    }
    if (!startNode || !endNode) return false;
    try {
      const r = document.createRange();
      r.setStart(startNode, startOff);
      r.setEnd(endNode, endOff);
      const txt = r.toString().replace(/\s+/g, " ").trim();
      if (txt.slice(0, 24) !== String(m.quote || "").slice(0, 24)) return false;
      return wrapRangeTextNodes(r, m);
    } catch (_) {
      return false;
    }
  }

  function restoreAllMarks() {
    marks.forEach((m) => restoreMarkInDOM(m));
    updateMarksBadge();
  }

  function positionToolbar(rect) {
    hlBar.classList.add("open");
    const bw = hlBar.offsetWidth || 260;
    const bh = hlBar.offsetHeight || 42;
    let left = rect.left + rect.width / 2 - bw / 2;
    left = Math.max(10, Math.min(window.innerWidth - bw - 10, left));
    let top = rect.top - bh - 10;
    if (top < 64) top = rect.bottom + 10;
    hlBar.style.left = left + "px";
    hlBar.style.top = top + "px";
  }

  function hideHlToolbar() {
    hlBar.classList.remove("open");
    hlNoteBox.classList.remove("open");
    pendingRange = null;
    editingMarkId = null;
  }

  function applyStyleToSelection(style, noteText) {
    if (editingMarkId) {
      const m = marks.find((x) => x.id === editingMarkId);
      if (!m) { hideHlToolbar(); return; }
      m.style = style;
      if (typeof noteText === "string") m.note = noteText.trim();
      document.querySelectorAll('.user-mark[data-mid="' + m.id + '"]').forEach((sp) => {
        sp.dataset.style = m.style;
        sp.classList.toggle("has-note", !!m.note);
        if (m.note) sp.title = m.note; else sp.removeAttribute("title");
      });
      saveMarks();
      hideHlToolbar();
      return;
    }
    if (!pendingRange) return;
    const container = getAnchorContainer(pendingRange.commonAncestorContainer);
    if (!container || !container.closest("article.articulo-medico")) { hideHlToolbar(); return; }
    const start = getTextOffsetIn(container, pendingRange.startContainer, pendingRange.startOffset);
    const end = getTextOffsetIn(container, pendingRange.endContainer, pendingRange.endOffset);
    const quote = pendingRange.toString().replace(/\s+/g, " ").trim();
    if (start < 0 || end <= start || !quote) { hideHlToolbar(); return; }

    const art = container.closest("article.articulo-medico");
    const capNum = parseInt((art?.id || "cap-0").replace("cap-", ""), 10) || 0;
    const capTitle = art?.querySelector("h1")?.textContent.trim() || ("Capítulo " + capNum);

    const markObj = {
      id: "m" + Date.now().toString(36) + Math.random().toString(36).slice(2, 6),
      cid: container.id,
      cap: capNum,
      capTitle,
      start,
      end,
      quote: quote.slice(0, 320),
      style,
      note: (noteText || "").trim(),
      ts: Date.now(),
    };
    const ok = wrapRangeTextNodes(pendingRange, markObj);
    if (ok) {
      marks.push(markObj);
      saveMarks();
    }
    window.getSelection()?.removeAllRanges();
    hideHlToolbar();
  }

  // Show toolbar on text selection inside chapters
  document.addEventListener("mouseup", (e) => {
    if (e.target.closest("#hl-toolbar, .modal-overlay, .lightbox-overlay, .topbar, .sidebar")) return;
    setTimeout(() => {
      const sel = window.getSelection();
      if (!sel || sel.isCollapsed || !sel.rangeCount) return;
      const r = sel.getRangeAt(0);
      const txt = r.toString().trim();
      if (txt.length < 2) return;
      const art = (r.commonAncestorContainer.nodeType === 1 ? r.commonAncestorContainer : r.commonAncestorContainer.parentElement)?.closest("article.articulo-medico");
      if (!art) return;
      pendingRange = r.cloneRange();
      editingMarkId = null;
      hlBtnDel.style.display = "none";
      hlNoteBox.classList.remove("open");
      hlNoteInput.value = "";
      positionToolbar(r.getBoundingClientRect());
    }, 10);
  });

  // Click existing mark to edit color/note or delete
  document.addEventListener("click", (e) => {
    if (e.target.closest("#hl-toolbar")) return;
    const um = e.target.closest(".user-mark");
    if (um) {
      const mid = um.dataset.mid;
      const m = marks.find((x) => x.id === mid);
      if (!m) return;
      pendingRange = null;
      editingMarkId = mid;
      hlBtnDel.style.display = "inline-block";
      hlNoteInput.value = m.note || "";
      hlNoteBox.classList.toggle("open", !!m.note);
      positionToolbar(um.getBoundingClientRect());
      return;
    }
    if (!window.getSelection()?.toString().trim()) {
      hideHlToolbar();
    }
  });

  hlBar.querySelectorAll("[data-style]").forEach((btn) => {
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      const style = btn.dataset.style;
      applyStyleToSelection(style, hlNoteBox.classList.contains("open") ? hlNoteInput.value : undefined);
    });
  });

  hlBtnNote.addEventListener("click", (e) => {
    e.stopPropagation();
    hlNoteBox.classList.toggle("open");
    if (hlNoteBox.classList.contains("open")) {
      hlNoteInput.focus();
      if (editingMarkId) {
        const m = marks.find((x) => x.id === editingMarkId);
        if (m) hlNoteInput.value = m.note || "";
      }
      if (hlBar.classList.contains("open")) {
        const rect = hlBar.getBoundingClientRect();
        if (rect.right > window.innerWidth - 10) hlBar.style.left = Math.max(10, window.innerWidth - hlBar.offsetWidth - 10) + "px";
      }
    }
  });

  hlNoteSave.addEventListener("click", (e) => {
    e.stopPropagation();
    const note = hlNoteInput.value.trim();
    if (editingMarkId) {
      const m = marks.find((x) => x.id === editingMarkId);
      if (m) applyStyleToSelection(m.style, note);
    } else {
      applyStyleToSelection("hl-yellow", note);
    }
  });

  hlNoteInput.addEventListener("keydown", (e) => {
    if (e.key === "Enter") { e.preventDefault(); hlNoteSave.click(); }
    else if (e.key === "Escape") hideHlToolbar();
  });

  hlBtnDel.addEventListener("click", (e) => {
    e.stopPropagation();
    if (!editingMarkId) return;
    unwrapMarkDOM(editingMarkId);
    marks = marks.filter((x) => x.id !== editingMarkId);
    saveMarks();
    hideHlToolbar();
  });

  // ---------- Modal "Mis marcas" (list, jump, export, import, clear) ----------
  const marksModal = document.getElementById("marks-modal");
  const btnMarks = document.getElementById("btn-open-marks");
  const btnMarksClose = document.getElementById("btn-close-marks");
  const marksList = document.getElementById("marks-list");
  const btnExportMarks = document.getElementById("btn-export-marks");
  const btnImportMarks = document.getElementById("btn-import-marks");
  const inpImportMarks = document.getElementById("inp-import-marks");
  const btnClearMarks = document.getElementById("btn-clear-marks");

  function renderMarksModal() {
    if (!marksList) return;
    if (marks.length === 0) {
      marksList.innerHTML = '<div class="search-empty">Aún no tienes marcas guardadas. Selecciona cualquier texto dentro de un capítulo para resaltarlo, subrayarlo o añadir una nota.</div>';
      return;
    }
    const sorted = [...marks].sort((a, b) => (a.cap - b.cap) || (a.ts - b.ts));
    marksList.innerHTML = sorted.map((m) => (
      '<div class="mark-card" data-mid="' + escapeHtml(m.id) + '">' +
        '<span class="mark-dot" data-style="' + escapeHtml(m.style) + '"></span>' +
        '<div class="mark-body">' +
          '<div class="mark-meta">Cap. ' + escapeHtml(String(m.cap || 0)) + ' · ' + escapeHtml(m.capTitle) + '</div>' +
          '<a class="mark-quote" href="#' + escapeHtml(m.cid) + '">«' + escapeHtml(m.quote) + '»</a>' +
          (m.note ? '<div class="mark-note">' + escapeHtml(m.note) + '</div>' : '') +
        '</div>' +
        '<button class="btn-ui mark-del-btn" data-mid="' + escapeHtml(m.id) + '" type="button" title="Eliminar marca">×</button>' +
      '</div>'
    )).join("");
    marksList.querySelectorAll(".mark-quote").forEach((a) => {
      a.addEventListener("click", () => { if (marksModal) marksModal.classList.remove("open"); });
    });
    marksList.querySelectorAll(".mark-del-btn").forEach((b) => {
      b.addEventListener("click", () => {
        const mid = b.dataset.mid;
        unwrapMarkDOM(mid);
        marks = marks.filter((x) => x.id !== mid);
        saveMarks();
        renderMarksModal();
      });
    });
  }

  if (btnMarks) btnMarks.addEventListener("click", () => { renderMarksModal(); marksModal?.classList.add("open"); });
  if (btnMarksClose) btnMarksClose.addEventListener("click", () => marksModal?.classList.remove("open"));
  if (marksModal) marksModal.addEventListener("click", (e) => { if (e.target === marksModal) marksModal.classList.remove("open"); });

  if (btnExportMarks) {
    btnExportMarks.addEventListener("click", () => {
      const blob = new Blob([JSON.stringify(marks, null, 2)], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = "marcas_" + bookSlug + ".json";
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
    });
  }
  if (btnImportMarks && inpImportMarks) {
    btnImportMarks.addEventListener("click", () => inpImportMarks.click());
    inpImportMarks.addEventListener("change", () => {
      const file = inpImportMarks.files?.[0];
      if (!file) return;
      const reader = new FileReader();
      reader.onload = () => {
        try {
          const parsed = JSON.parse(String(reader.result));
          if (!Array.isArray(parsed)) return;
          const existing = new Set(marks.map((x) => x.id));
          const validStyles = new Set(["hl-yellow", "hl-green", "hl-blue", "hl-pink", "ul-blue", "ul-red"]);
          parsed.forEach((m) => {
            if (
              m &&
              typeof m.id === "string" &&
              !existing.has(m.id) &&
              typeof m.cid === "string" &&
              typeof m.quote === "string" &&
              Number.isInteger(m.start) &&
              Number.isInteger(m.end) &&
              m.start >= 0 &&
              m.end > m.start
            ) {
              const clean = {
                id: m.id,
                cid: m.cid,
                cap: Number.isFinite(Number(m.cap)) ? Number(m.cap) : 0,
                capTitle: typeof m.capTitle === "string" ? m.capTitle : "",
                start: m.start,
                end: m.end,
                quote: m.quote.slice(0, 320),
                style: validStyles.has(m.style) ? m.style : "hl-yellow",
                note: typeof m.note === "string" ? m.note : "",
                ts: Number.isFinite(Number(m.ts)) ? Number(m.ts) : Date.now(),
              };
              marks.push(clean);
              restoreMarkInDOM(clean);
            }
          });
          saveMarks();
          renderMarksModal();
        } catch (_) {
          alert("El archivo JSON no tiene un formato válido de marcas.");
        }
        inpImportMarks.value = "";
      };
      reader.readAsText(file);
    });
  }
  if (btnClearMarks) {
    btnClearMarks.addEventListener("click", () => {
      if (marks.length === 0) return;
      if (!confirm("¿Eliminar todas las marcas y notas guardadas (" + marks.length + ")?")) return;
      marks.forEach((m) => unwrapMarkDOM(m.id));
      marks = [];
      saveMarks();
      renderMarksModal();
    });
  }

  // Restore saved highlights right after load
  if (marks.length > 0) {
    window.requestAnimationFrame(restoreAllMarks);
  } else {
    updateMarksBadge();
  }

  // =====================================================================
  // TOOLTIP BILINGÜE (ES / EN) DE ABREVIATURAS MÉDICAS
  // Inspecciona solo la palabra bajo el cursor (0 nodos extra, 0 ms carga)
  // =====================================================================
  const GLOSARIO_ABREV = {
    FA: ["Fibrilación auricular", "Atrial fibrillation (AF)"],
    AF: ["Fibrilación auricular", "Atrial fibrillation"],
    FLA: ["Flúter (aleteo) auricular", "Atrial flutter (AFL)"],
    AFL: ["Flúter (aleteo) auricular", "Atrial flutter"],
    TV: ["Taquicardia ventricular", "Ventricular tachycardia (VT)"],
    VT: ["Taquicardia ventricular", "Ventricular tachycardia"],
    TVMS: ["Taquicardia ventricular monomórfica sostenida", "Sustained monomorphic ventricular tachycardia (SMVT)"],
    SMVT: ["Taquicardia ventricular monomórfica sostenida", "Sustained monomorphic ventricular tachycardia"],
    TVNS: ["Taquicardia ventricular no sostenida", "Nonsustained ventricular tachycardia (NSVT)"],
    NSVT: ["Taquicardia ventricular no sostenida", "Nonsustained ventricular tachycardia"],
    TVP: ["Taquicardia ventricular polimórfica", "Polymorphic ventricular tachycardia (PVT)"],
    PVT: ["Taquicardia ventricular polimórfica", "Polymorphic ventricular tachycardia"],
    TVPC: ["Taquicardia ventricular polimórfica catecolaminérgica", "Catecholaminergic polymorphic ventricular tachycardia (CPVT)"],
    CPVT: ["Taquicardia ventricular polimórfica catecolaminérgica", "Catecholaminergic polymorphic ventricular tachycardia"],
    FV: ["Fibrilación ventricular", "Ventricular fibrillation (VF)"],
    VF: ["Fibrilación ventricular", "Ventricular fibrillation"],
    TSV: ["Taquicardia supraventricular", "Supraventricular tachycardia (SVT)"],
    SVT: ["Taquicardia supraventricular", "Supraventricular tachycardia"],
    TSVP: ["Taquicardia supraventricular paroxística", "Paroxysmal supraventricular tachycardia (PSVT)"],
    PSVT: ["Taquicardia supraventricular paroxística", "Paroxysmal supraventricular tachycardia"],
    TRNAV: ["Taquicardia por reentrada nodal auriculoventricular", "Atrioventricular nodal reentrant tachycardia (AVNRT)"],
    AVNRT: ["Taquicardia por reentrada nodal auriculoventricular", "Atrioventricular nodal reentrant tachycardia"],
    TRAV: ["Taquicardia por reentrada auriculoventricular", "Atrioventricular reentrant tachycardia (AVRT)"],
    AVRT: ["Taquicardia por reentrada auriculoventricular", "Atrioventricular reentrant tachycardia"],
    TA: ["Taquicardia auricular", "Atrial tachycardia (AT)"],
    AT: ["Taquicardia auricular", "Atrial tachycardia"],
    TSI: ["Taquicardia sinusal inapropiada", "Inappropriate sinus tachycardia (IST)"],
    IST: ["Taquicardia sinusal inapropiada", "Inappropriate sinus tachycardia"],
    PJRT: ["Taquicardia recíproca permanente de la unión", "Permanent junctional reciprocating tachycardia"],
    POTS: ["Síndrome de taquicardia ortostática postural", "Postural orthostatic tachycardia syndrome"],
    WPW: ["Síndrome de Wolff-Parkinson-White", "Wolff-Parkinson-White syndrome"],
    TdP: ["Torsades de pointes (taquicardia ventricular helicoidal)", "Torsades de pointes"],
    EV: ["Extrasístole ventricular", "Premature ventricular contraction (PVC)"],
    PVC: ["Extrasístole ventricular", "Premature ventricular contraction"],
    PVCs: ["Extrasístoles ventriculares", "Premature ventricular contractions"],
    ESV: ["Extrasístole supraventricular / auricular", "Premature atrial contraction (PAC)"],
    AES: ["Extraestímulo auricular", "Atrial extrastimulus"],
    PAC: ["Extrasístole auricular", "Premature atrial contraction"],
    VES: ["Extraestímulo ventricular", "Ventricular extrastimulus"],
    SND: ["Disfunción del nodo sinusal", "Sinus node dysfunction"],
    DNS: ["Disfunción del nodo sinusal", "Sinus node dysfunction (SND)"],
    SSS: ["Síndrome del seno enfermo", "Sick sinus syndrome"],
    SA: ["Sinoauricular / nodo sinoauricular", "Sinoatrial / SA node"],
    SAN: ["Nodo sinoauricular", "Sinoatrial node"],
    AV: ["Auriculoventricular", "Atrioventricular"],
    NAV: ["Nodo auriculoventricular", "Atrioventricular node (AVN)"],
    AVN: ["Nodo auriculoventricular", "Atrioventricular node"],
    BAV: ["Bloqueo auriculoventricular", "Atrioventricular block (AVB)"],
    AVB: ["Bloqueo auriculoventricular", "Atrioventricular block"],
    BRD: ["Bloqueo de rama derecha", "Right bundle branch block (RBBB)"],
    BRDHH: ["Bloqueo completo de rama derecha del haz de His", "Right bundle branch block (RBBB)"],
    RBBB: ["Bloqueo de rama derecha", "Right bundle branch block"],
    BRI: ["Bloqueo de rama izquierda", "Left bundle branch block (LBBB)"],
    BRIHH: ["Bloqueo completo de rama izquierda del haz de His", "Left bundle branch block (LBBB)"],
    LBBB: ["Bloqueo de rama izquierda", "Left bundle branch block"],
    BBB: ["Bloqueo de rama", "Bundle branch block"],
    BBR: ["Reentrada rama a rama", "Bundle branch reentry"],
    BBRVT: ["Taquicardia ventricular por reentrada rama a rama", "Bundle branch reentrant ventricular tachycardia"],
    HBP: ["Estimulación del haz de His", "His bundle pacing"],
    LBBAP: ["Estimulación del área de la rama izquierda", "Left bundle branch area pacing"],
    CSP: ["Estimulación del sistema de conducción", "Conduction system pacing"],
    RVP: ["Estimulación ventricular derecha", "Right ventricular pacing"],
    AD: ["Aurícula derecha", "Right atrium (RA)"],
    RA: ["Aurícula derecha", "Right atrium"],
    AI: ["Aurícula izquierda", "Left atrium (LA)"],
    LA: ["Aurícula izquierda", "Left atrium"],
    VD: ["Ventrículo derecho", "Right ventricle (RV)"],
    RV: ["Ventrículo derecho", "Right ventricle"],
    VI: ["Ventrículo izquierdo", "Left ventricle (LV)"],
    LV: ["Ventrículo izquierdo", "Left ventricle"],
    OAI: ["Orejuela auricular izquierda", "Left atrial appendage (LAA)"],
    LAA: ["Orejuela auricular izquierda", "Left atrial appendage"],
    LAAO: ["Cierre de orejuela auricular izquierda", "Left atrial appendage occlusion"],
    SC: ["Seno coronario", "Coronary sinus (CS)"],
    CS: ["Seno coronario", "Coronary sinus"],
    VCS: ["Vena cava superior", "Superior vena cava (SVC)"],
    SVC: ["Vena cava superior", "Superior vena cava"],
    VCI: ["Vena cava inferior", "Inferior vena cava (IVC)"],
    IVC: ["Vena cava inferior", "Inferior vena cava"],
    VP: ["Vena pulmonar", "Pulmonary vein (PV)"],
    VPs: ["Venas pulmonares", "Pulmonary veins (PVs)"],
    PV: ["Vena pulmonar", "Pulmonary vein"],
    PVI: ["Aislamiento de venas pulmonares", "Pulmonary vein isolation"],
    AVP: ["Aislamiento de venas pulmonares", "Pulmonary vein isolation (PVI)"],
    ICT: ["Istmo cavotricuspídeo", "Cavotricuspid isthmus (CTI)"],
    CTI: ["Istmo cavotricuspídeo", "Cavotricuspid isthmus"],
    TSVD: ["Tracto de salida del ventrículo derecho", "Right ventricular outflow tract (RVOT)"],
    RVOT: ["Tracto de salida del ventrículo derecho", "Right ventricular outflow tract"],
    TSVI: ["Tracto de salida del ventrículo izquierdo", "Left ventricular outflow tract (LVOT)"],
    LVOT: ["Tracto de salida del ventrículo izquierdo", "Left ventricular outflow tract"],
    DAI: ["Desfibrilador automático implantable", "Implantable cardioverter-defibrillator (ICD)"],
    CDI: ["Cardiodesfibrilador implantable", "Implantable cardioverter-defibrillator (ICD)"],
    ICD: ["Desfibrilador automático implantable", "Implantable cardioverter-defibrillator"],
    EVICD: ["DAI extravascular", "Extravascular ICD"],
    TRC: ["Terapia de resincronización cardíaca", "Cardiac resynchronization therapy (CRT)"],
    CRT: ["Terapia de resincronización cardíaca", "Cardiac resynchronization therapy"],
    BiV: ["Estimulación biventricular", "Biventricular pacing"],
    FEVI: ["Fracción de eyección del ventrículo izquierdo", "Left ventricular ejection fraction (LVEF)"],
    LVEF: ["Fracción de eyección del ventrículo izquierdo", "Left ventricular ejection fraction"],
    FEVD: ["Fracción de eyección del ventrículo derecho", "Right ventricular ejection fraction (RVEF)"],
    RVEF: ["Fracción de eyección del ventrículo derecho", "Right ventricular ejection fraction"],
    IC: ["Insuficiencia cardíaca", "Heart failure (HF)"],
    HF: ["Insuficiencia cardíaca", "Heart failure"],
    ICFEr: ["Insuficiencia cardíaca con fracción de eyección reducida", "Heart failure with reduced ejection fraction (HFrEF)"],
    HFrEF: ["Insuficiencia cardíaca con fracción de eyección reducida", "Heart failure with reduced ejection fraction"],
    EAC: ["Enfermedad arterial coronaria", "Coronary artery disease (CAD)"],
    CAD: ["Enfermedad arterial coronaria", "Coronary artery disease"],
    IAM: ["Infarto agudo de miocardio", "Acute myocardial infarction (MI)"],
    MI: ["Infarto de miocardio", "Myocardial infarction"],
    MCH: ["Miocardiopatía hipertrófica", "Hypertrophic cardiomyopathy (HCM)"],
    HCM: ["Miocardiopatía hipertrófica", "Hypertrophic cardiomyopathy"],
    MCHo: ["Miocardiopatía hipertrófica obstructiva", "Obstructive HCM (oHCM)"],
    MCD: ["Miocardiopatía dilatada", "Dilated cardiomyopathy (DCM)"],
    DCM: ["Miocardiopatía dilatada", "Dilated cardiomyopathy"],
    MA: ["Miocardiopatía arritmogénica", "Arrhythmogenic cardiomyopathy (ACM)"],
    ACM: ["Miocardiopatía arritmogénica", "Arrhythmogenic cardiomyopathy"],
    MARVD: ["Miocardiopatía arritmogénica del ventrículo derecho", "Arrhythmogenic right ventricular cardiomyopathy (ARVC)"],
    ARVC: ["Miocardiopatía arritmogénica del ventrículo derecho", "Arrhythmogenic right ventricular cardiomyopathy"],
    NDLVC: ["Miocardiopatía no dilatada del ventrículo izquierdo", "Non-dilated left ventricular cardiomyopathy"],
    CC: ["Cardiopatía congénita", "Congenital heart disease (CHD)"],
    ACHD: ["Cardiopatía congénita del adulto", "Adult congenital heart disease"],
    MSC: ["Muerte súbita cardíaca", "Sudden cardiac death (SCD)"],
    SCD: ["Muerte súbita cardíaca", "Sudden cardiac death"],
    LQTS: ["Síndrome de QT largo", "Long QT syndrome"],
    SQTL: ["Síndrome de QT largo", "Long QT syndrome (LQTS)"],
    SQTS: ["Síndrome de QT corto", "Short QT syndrome"],
    SQTC: ["Síndrome de QT corto", "Short QT syndrome (SQTS)"],
    BrS: ["Síndrome de Brugada", "Brugada syndrome"],
    ERS: ["Síndrome de repolarización precoz", "Early repolarization syndrome"],
    ACV: ["Accidente cerebrovascular", "Stroke / cerebrovascular accident"],
    SAOS: ["Síndrome de apnea obstructiva del sueño", "Obstructive sleep apnea (OSA)"],
    OSA: ["Apnea obstructiva del sueño", "Obstructive sleep apnea"],
    EEF: ["Estudio electrofisiológico", "Electrophysiology study (EPS)"],
    EP: ["Electrofisiología", "Electrophysiology"],
    EPS: ["Estudio electrofisiológico", "Electrophysiology study"],
    EIC: ["Ecocardiografía intracardíaca", "Intracardiac echocardiography (ICE)"],
    ICE: ["Ecocardiografía intracardíaca", "Intracardiac echocardiography"],
    ETE: ["Ecocardiografía transesofágica", "Transesophageal echocardiography (TEE)"],
    TEE: ["Ecocardiografía transesofágica", "Transesophageal echocardiography"],
    RMC: ["Resonancia magnética cardíaca", "Cardiac magnetic resonance (CMR)"],
    CMR: ["Resonancia magnética cardíaca", "Cardiac magnetic resonance"],
    RTG: ["Realce tardío de gadolinio", "Late gadolinium enhancement (LGE)"],
    LGE: ["Realce tardío de gadolinio", "Late gadolinium enhancement"],
    TC: ["Tomografía computarizada", "Computed tomography (CT)"],
    ECG: ["Electrocardiograma", "Electrocardiogram"],
    EGM: ["Electrograma intracardíaco", "Intracardiac electrogram"],
    RF: ["Radiofrecuencia", "Radiofrequency"],
    PFA: ["Ablación por campo pulsado (electroporación irreversible)", "Pulsed-field ablation"],
    IRE: ["Electroporación irreversible", "Irreversible electroporation"],
    CFAE: ["Electrogramas auriculares complejos fraccionados", "Complex fractionated atrial electrograms"],
    FIRM: ["Mapeo de impulsos focales y rotores", "Focal impulse and rotor modulation"],
    FAA: ["Fármacos antiarrítmicos", "Antiarrhythmic drugs (AAD)"],
    AAD: ["Fármacos antiarrítmicos", "Antiarrhythmic drugs"],
    ACO: ["Anticoagulación oral", "Oral anticoagulation (OAC)"],
    OAC: ["Anticoagulación oral", "Oral anticoagulation"],
    ACOD: ["Anticoagulantes orales directos", "Direct oral anticoagulants (DOAC)"],
    DOAC: ["Anticoagulantes orales directos", "Direct oral anticoagulants"],
    AVK: ["Antagonistas de la vitamina K", "Vitamin K antagonists (VKA)"],
    VKA: ["Antagonistas de la vitamina K", "Vitamin K antagonists"],
    BB: ["Betabloqueantes", "Beta-blockers"],
    BCC: ["Bloqueadores de canales de calcio", "Calcium channel blockers (CCB)"],
    CCB: ["Bloqueadores de canales de calcio", "Calcium channel blockers"],
    PRE: ["Período refractario efectivo", "Effective refractory period (ERP)"],
    ERP: ["Período refractario efectivo", "Effective refractory period"],
    PRR: ["Período refractario relativo", "Relative refractory period (RRP)"],
    PRF: ["Período refractario funcional", "Functional refractory period (FRP)"],
    LCT: ["Longitud de ciclo de la taquicardia", "Tachycardia cycle length (TCL)"],
    TCL: ["Longitud de ciclo de la taquicardia", "Tachycardia cycle length"],
    PPI: ["Intervalo posestimulación", "Postpacing interval"],
    IPE: ["Intervalo posestimulación", "Postpacing interval (PPI)"],
    SACT: ["Tiempo de conducción sinoauricular", "Sinoatrial conduction time"],
    TCSA: ["Tiempo de conducción sinoauricular", "Sinoatrial conduction time (SACT)"],
    SNRT: ["Tiempo de recuperación del nodo sinusal", "Sinus node recovery time"],
    TRNS: ["Tiempo de recuperación del nodo sinusal", "Sinus node recovery time (SNRT)"],
    CSNRT: ["Tiempo de recuperación del nodo sinusal corregido", "Corrected sinus node recovery time"],
    TRNSC: ["Tiempo de recuperación del nodo sinusal corregido", "Corrected sinus node recovery time (CSNRT)"],
    PA: ["Potencial de acción", "Action potential (AP)"],
    AP: ["Potencial de acción", "Action potential"],
    DPA: ["Duración del potencial de acción", "Action potential duration (APD)"],
    APD: ["Duración del potencial de acción", "Action potential duration"],
    EAD: ["Posdespolarización precoz", "Early afterdepolarization"],
    DAD: ["Posdespolarización tardía", "Delayed afterdepolarization"],
    ATP: ["Estimulación antitaquicardia / trifosfato de adenosina", "Antitachycardia pacing / adenosine triphosphate"],
    SR: ["Retículo sarcoplásmico", "Sarcoplasmic reticulum"],
    RS: ["Retículo sarcoplásmico / ritmo sinusal", "Sarcoplasmic reticulum / sinus rhythm"],
    RSN: ["Ritmo sinusal normal", "Normal sinus rhythm (NSR)"],
    NSR: ["Ritmo sinusal normal", "Normal sinus rhythm"],
    IRA: ["Insuficiencia renal aguda", "Acute kidney injury (AKI)"],
    AKI: ["Insuficiencia renal aguda", "Acute kidney injury"],
    TMGD: ["Terapia médica guiada por las guías", "Guideline-directed medical therapy (GDMT)"],
    GDMT: ["Terapia médica guiada por las guías", "Guideline-directed medical therapy"],
    ESC: ["Sociedad Europea de Cardiología", "European Society of Cardiology"],
    EACTS: ["Asociación Europea de Cirugía Cardiotorácica", "European Association for Cardio-Thoracic Surgery"],
    AHA: ["Asociación Estadounidense del Corazón", "American Heart Association"],
    ACC: ["Colegio Estadounidense de Cardiología", "American College of Cardiology"],
    EHRA: ["Asociación Europea del Ritmo Cardíaco", "European Heart Rhythm Association"],
    HRS: ["Sociedad del Ritmo Cardíaco", "Heart Rhythm Society"],
    APHRS: ["Sociedad del Ritmo Cardíaco de Asia-Pacífico", "Asia Pacific Heart Rhythm Society"],
    LAHRS: ["Sociedad Latinoamericana del Ritmo Cardíaco", "Latin American Heart Rhythm Society"],
    PACES: ["Sociedad de Electrofisiología Pediátrica y Congénita", "Pediatric and Congenital Electrophysiology Society"],
    ISACHD: ["Sociedad Internacional de Cardiopatías Congénitas del Adulto", "International Society for Adult Congenital Heart Disease"],
    ACLS: ["Soporte vital cardiovascular avanzado", "Advanced Cardiovascular Life Support"],
    COR: ["Clase de recomendación", "Class of Recommendation"],
    LOE: ["Nivel de evidencia", "Level of Evidence"],
    HR: ["Razón de riesgo instantáneo", "Hazard ratio"],
    OR: ["Razón de momios / odds ratio", "Odds ratio"],
    RR: ["Riesgo relativo", "Relative risk"],
    IC95: ["Intervalo de confianza del 95 %", "95% confidence interval"],
    HRA: ["Aurícula derecha alta", "High right atrium"],
    RVA: ["Ápex del ventrículo derecho", "Right ventricular apex"],
    SHP: ["Sistema de His-Purkinje", "His-Purkinje system"],
    HPS: ["Sistema de His-Purkinje", "His-Purkinje system"],
    VA: ["Vía accesoria / arritmia ventricular", "Accessory pathway / ventricular arrhythmia"],
    BT: ["Vía accesoria (bypass tract)", "Bypass tract"],
    AEF: ["Fístula atrioesofágica", "Atrioesophageal fistula"],
  };

  const medicalGlossaryEnabled =
    (body && body.dataset && body.dataset.medicalGlossary === "1") || bookSlug === "zipes";
  const tt = document.createElement("div");
  tt.className = "abbr-tooltip";
  tt.id = "abbr-tooltip";
  if (medicalGlossaryEnabled) body.appendChild(tt);

  let ttTimer = null;
  let lastWord = "";

  function wordAtPoint(x, y) {
    let node = null;
    let offset = 0;
    if (document.caretRangeFromPoint) {
      const r = document.caretRangeFromPoint(x, y);
      if (!r) return null;
      node = r.startContainer;
      offset = r.startOffset;
    } else if (document.caretPositionFromPoint) {
      const p = document.caretPositionFromPoint(x, y);
      if (!p) return null;
      node = p.offsetNode;
      offset = p.offset;
    }
    if (!node || node.nodeType !== 3) return null;
    if (!node.parentElement?.closest("article.articulo-medico")) return null;
    const text = node.nodeValue || "";
    const isWord = (ch) => /[A-Za-zÁÉÍÓÚÜÑáéíóúüñ0-9]/.test(ch);
    let s = offset;
    let e = offset;
    while (s > 0 && isWord(text[s - 1])) s--;
    while (e < text.length && isWord(text[e])) e++;
    const word = text.slice(s, e);
    if (!word || word.length < 2 || word.length > 8) return null;
    return word;
  }

  function hideTooltip() {
    tt.classList.remove("open");
    lastWord = "";
  }

  if (medicalGlossaryEnabled) {
    document.addEventListener("pointermove", (e) => {
      if (e.pointerType === "touch") return;
      if (e.target.closest("#hl-toolbar, .modal-overlay, .lightbox-overlay, .topbar, .sidebar")) {
        hideTooltip();
        return;
      }
      clearTimeout(ttTimer);
      ttTimer = setTimeout(() => {
        const w = wordAtPoint(e.clientX, e.clientY);
        if (!w) { hideTooltip(); return; }
        const entry = Object.prototype.hasOwnProperty.call(GLOSARIO_ABREV, w) ? GLOSARIO_ABREV[w] : null;
        if (!entry) { hideTooltip(); return; }
        if (w !== lastWord) {
          lastWord = w;
          tt.innerHTML =
            '<div class="abbr-tt-head">' + escapeHtml(w) + '</div>' +
            '<div class="abbr-tt-row"><span class="abbr-tt-lang">ES</span>' + escapeHtml(entry[0]) + '</div>' +
            '<div class="abbr-tt-row"><span class="abbr-tt-lang en">EN</span>' + escapeHtml(entry[1]) + '</div>';
        }
        tt.classList.add("open");
        const tw = tt.offsetWidth || 260;
        const th = tt.offsetHeight || 72;
        let left = e.clientX + 14;
        let top = e.clientY + 18;
        if (left + tw > window.innerWidth - 10) left = e.clientX - tw - 12;
        if (top + th > window.innerHeight - 10) top = e.clientY - th - 12;
        tt.style.left = Math.max(8, left) + "px";
        tt.style.top = Math.max(60, top) + "px";
      }, 90);
    }, { passive: true });

    window.addEventListener("scroll", hideTooltip, { passive: true });
  }

  // ---------- Keyboard Shortcuts ----------
  document.addEventListener("keydown", (e) => {
    const inInput = ["INPUT", "TEXTAREA"].includes(document.activeElement?.tagName);
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
      e.preventDefault();
      openSearch();
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "b") {
      e.preventDefault();
      toggleSidebar();
    } else if (e.key === "[" && !inInput) {
      e.preventDefault();
      toggleSidebar();
    } else if (e.key === "Escape") {
      closeSearch();
      closeLightbox();
      hideHlToolbar();
      hideTooltip();
      hideResumeToast();
      marksModal?.classList.remove("open");
      themePicker?.classList.remove("open");
      btnTheme?.setAttribute("aria-expanded", "false");
    } else if (e.key === "/" && !inInput) {
      e.preventDefault();
      openSearch();
    }
  });

  restoreSavedReadingPos();
  onScrollFrame();
})();
