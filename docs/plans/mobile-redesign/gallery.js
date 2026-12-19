(function () {
	var KEY = "ht-mobile-theme";
	var body = document.body;
	function apply(theme) {
		var dark = theme === "dark";
		body.classList.toggle("dark-page", dark);
		document.querySelectorAll(".phone").forEach(function (p) {
			if (p.hasAttribute("data-fixed-theme")) return;
			p.classList.toggle("dark", dark);
		});
		var btn = document.getElementById("theme-toggle");
		if (btn) btn.textContent = dark ? "Light" : "Dark";
	}
	var saved = "light";
	try { saved = localStorage.getItem(KEY) || "light"; } catch (e) {}
	apply(saved);
	document.addEventListener("click", function (e) {
		if (e.target.id === "theme-toggle") {
			saved = saved === "dark" ? "light" : "dark";
			try { localStorage.setItem(KEY, saved); } catch (err) {}
			apply(saved);
		}
		if (e.target.id === "anno-toggle") {
			body.classList.toggle("hide-anno");
			e.target.textContent = body.classList.contains("hide-anno") ? "Show labels" : "Hide labels";
		}
	});
})();
