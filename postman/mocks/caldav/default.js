// RFC 4791 fixture: discovery, calendar-query, conditional event writes, and failures.
const http = require("http");
const prefix = "/caldav";
const calendar = `${prefix}/calendars/default/`;
const seed = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:CalDAV simulation\r\nBEGIN:VEVENT\r\nUID:remote-seed\r\nSUMMARY:Remote meeting\r\nDTSTART:20261023T090000Z\r\nDTEND:20261023T100000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
const escapeXml = value => value.replace(/[<>&"']/g, c => ({ "<": "&lt;", ">": "&gt;", "&": "&amp;", '"': "&quot;", "'": "&apos;" }[c]));
const multistatus = entries => `<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">${entries.join("")}</d:multistatus>`;
const properties = (href, body) => `<d:response><d:href>${escapeXml(href)}</d:href><d:propstat><d:prop>${body}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>`;
const defaults = { auth_failure: false, delay_ms: 0, delay_method: null, fail_method: null, fail_after_writes: null };
const methods = new Set(["PROPFIND", "REPORT", "GET", "PUT", "DELETE"]);
const validControl = (key, value) => {
  if (key === "auth_failure") return typeof value === "boolean";
  if (key === "delay_ms") return Number.isInteger(value) && value >= 0 && value <= 30000;
  if (key === "delay_method" || key === "fail_method") return value === null || methods.has(value);
  if (key === "fail_after_writes") return value === null || (Number.isInteger(value) && value >= 0 && value <= 10000);
  return false;
};

http.createServer(async (req, res) => {
  let path = new URL(req.url, "http://localhost").pathname.replace(/^\/caldav(?=\/|$)/, "");
  if (!path.endsWith("/") && !path.endsWith(".ics") && !path.startsWith("/__")) path += "/";
  let state = await pm.state.get("caldav.data");
  if (!state || (req.method === "POST" && path === "/__reset")) {
    state = { version: 1, fail: false, writes: 0, config: { ...defaults }, events: { [`${calendar}seed.ics`]: { source: seed, etag: '"v1"' } } };
    await pm.state.set("caldav.data", state);
  }
  state.writes ??= 0;
  state.config = { ...defaults, ...state.config };
  const send = (status, body = "", headers = {}) => {
    if (res.destroyed) return;
    res.writeHead(status, { "Content-Type": "text/plain; charset=utf-8", "X-Content-Type-Options": "nosniff", ...headers });
    res.end(body);
  };
  if (req.method === "POST" && path === "/__reset") return send(204);
  if (req.method === "GET" && path === "/__state") return send(200, JSON.stringify(state), { "Content-Type": "application/json" });
  if (req.method === "POST" && path === "/__configure") {
    try {
      const source = Buffer.isBuffer(req.body) ? req.body.toString("utf8") : req.body;
      if (typeof source !== "string" || Buffer.byteLength(source) > 4096) throw new Error("Expected a JSON object up to 4096 bytes");
      const changes = JSON.parse(source);
      if (!changes || typeof changes !== "object" || Array.isArray(changes) || !Object.entries(changes).every(([key, value]) => validControl(key, value))) throw new Error("Unknown control or invalid value");
      state.config = { ...state.config, ...changes };
      await pm.state.set("caldav.data", state);
      return send(204);
    } catch {
      return send(400, JSON.stringify({ error: "Invalid CalDAV fixture configuration" }), { "Content-Type": "application/json" });
    }
  }
  if (req.method === "POST" && path === "/__fail") { state.fail = true; await pm.state.set("caldav.data", state); return send(204); }
  if (req.method === "POST" && path === "/__race") { state.race = true; await pm.state.set("caldav.data", state); return send(204); }
  const config = state.config;
  const respond = async (status, body = "", headers = {}) => {
    // Delaying only the reply lets a timed-out write remain committed remotely.
    if (config.delay_ms && (config.delay_method === null || config.delay_method === req.method)) await new Promise(resolve => setTimeout(resolve, config.delay_ms));
    return send(status, body, headers);
  };
  const xml = body => respond(207, body, { "Content-Type": "application/xml; charset=utf-8" });
  if (config.auth_failure) return respond(401, "Authentication required", { "WWW-Authenticate": 'Basic realm="CalDAV fixture"' });
  const configuredFailure = (config.fail_method !== null || config.fail_after_writes !== null)
    && (config.fail_method === null || config.fail_method === req.method)
    && state.writes >= (config.fail_after_writes ?? 0);
  if (state.fail || configuredFailure) return respond(503, "<html>Calendar server unavailable</html>", { "Content-Type": "text/html" });
  if (req.method === "PROPFIND") {
    if (req.headers.depth !== "0" && req.headers.depth !== "1") return respond(400, "Depth required");
    if (path === "/" || path === "") return xml(multistatus([properties(`${prefix}/`, `<d:current-user-principal><d:href>${prefix}/principals/user/</d:href></d:current-user-principal><d:resourcetype><d:collection/></d:resourcetype>`)]));
    if (path === "/principals/user/") return xml(multistatus([properties(`${prefix}${path}`, `<c:calendar-home-set><d:href>../../calendars/</d:href></c:calendar-home-set>`)]));
    if (path === "/calendars/" || path === "/calendars/default/") return xml(multistatus([properties(calendar, '<d:resourcetype><d:collection/><c:calendar/></d:resourcetype><d:displayname>Work &amp; Home</d:displayname><d:current-user-privilege-set><d:privilege><d:write/></d:privilege></d:current-user-privilege-set><c:supported-calendar-component-set><c:comp name="VEVENT"/></c:supported-calendar-component-set>')]));
    return respond(404);
  }
  if (req.method === "REPORT" && path === "/calendars/default/") {
    if (req.headers.depth !== "1") return respond(400, "Depth: 1 required");
    return xml(multistatus(Object.entries(state.events).map(([href, event]) => properties(href, `<d:getetag>${escapeXml(event.etag)}</d:getetag><c:calendar-data><![CDATA[${event.source.replaceAll("]]>", "]]]]><![CDATA[>")}]]></c:calendar-data>`))));
  }
  if (path.startsWith("/calendars/default/") && path.endsWith(".ics")) {
    const href = `${prefix}${path}`;
    const event = state.events[href];
    if (req.method === "GET") return event ? respond(200, event.source, { ETag: event.etag, "Content-Type": "text/calendar" }) : respond(404);
    if (req.method === "PUT" || req.method === "DELETE") {
      if (state.race && event) {
        state.race = false;
        event.source = event.source.replace(/SUMMARY:[^\r\n]*/, "SUMMARY:Remote race winner");
        event.etag = `"v${++state.version}"`;
        await pm.state.set("caldav.data", state);
        return respond(412);
      }
      if (event ? req.headers["if-match"] !== event.etag : req.headers["if-none-match"] !== "*") return respond(412);
      if (req.method === "DELETE") { delete state.events[href]; state.writes++; await pm.state.set("caldav.data", state); return respond(204); }
      const source = Buffer.isBuffer(req.body) ? req.body.toString("utf8") : typeof req.body === "string" ? req.body : "";
      if (!source.startsWith("BEGIN:VCALENDAR") || !source.includes("BEGIN:VEVENT")) return respond(400, "Valid calendar required");
      const etag = `"v${++state.version}"`;
      state.events[href] = { source, etag };
      state.writes++;
      await pm.state.set("caldav.data", state);
      return respond(event ? 204 : 201, "", { ETag: etag });
    }
  }
  return respond(501, "Operation not modeled by this RFC 4791 fixture");
}).listen(process.env.PORT || 49148);
