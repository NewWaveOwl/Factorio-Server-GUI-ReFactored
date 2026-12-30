-- Never serialize engine objects, commands, chat or credentials. Only the
-- server writes files. This transient cache is never used to affect gameplay.
local filename = "fsm-telemetry.json"
local max_json_bytes = 256 * 1024 - 1 -- Reserve the final newline in the frame.
local cache

local function research(force)
  local data = {force = force.name, queue = {}, packs = {}}
  local current = force.current_research
  if current then
    data.current = current.name
    data.level = current.level
    data.progress = force.research_progress
    for _, pack in pairs(current.research_unit_ingredients) do
      data.packs[#data.packs + 1] = {name = pack.name, amount = pack.amount}
    end
  end
  -- Entry 1 is active. Future levels can share its LuaTechnology object.
  local queue = force.research_queue or {}
  for i = 2, #queue do
    data.queue[#data.queue + 1] = queue[i].name
  end
  return data
end

-- One sample per eight tiles. Do not generate terrain or reveal uncharted chunks.
local function chart(force, surface)
  local center = force.get_spawn_position(surface)
  for _, p in pairs(force.connected_players) do
    if p.physical_surface == surface then
      center = p.physical_position
      break
    end
  end
  local x0, y0 = math.floor(center.x / 8) * 8 - 64, math.floor(center.y / 8) * 8 - 64
  local cells = {}
  for y = y0, y0 + 128, 8 do
    for x = x0, x0 + 128, 8 do
      local chunk = {math.floor(x / 32), math.floor(y / 32)}
      local cell = "?"
      if force.is_chunk_charted(surface, chunk) and surface.is_chunk_generated(chunk) then
        cell = surface.get_tile(x, y).prototype.fluid and "~" or "."
      end
      cells[#cells + 1] = cell
    end
  end
  return {x = x0, y = y0, cells = table.concat(cells)}
end

local function flows(area, kind, stats, budget)
  local made, used = stats.input_counts, stats.output_counts
  local function add(name)
    budget.left = budget.left - 1
    if budget.left < 0 then return false end
    area.flows[#area.flows + 1] = {
      name = name, kind = kind, made = made[name] or 0, used = used[name] or 0
    }
    return true
  end
  for name in pairs(made) do
    if not add(name) then return false end
  end
  for name in pairs(used) do
    if not made[name] and not add(name) then return false end
  end
  return true
end

-- These are gauges, never inputs to the cumulative production counters.
-- Aggregate the network's available stock across qualities separately.
local function stock(networks)
  local counts, rows, visited = {}, {}, 0
  if #networks > 128 then return nil end
  for _, network in pairs(networks) do
    for _, item in pairs(network.get_contents()) do
      visited = visited + 1
      if visited > 4096 then return nil end
      local quality = item.quality or "normal"
      local by_quality = counts[item.name] or {}
      counts[item.name] = by_quality
      if not by_quality[quality] then
        local row = {name = item.name, quality = quality, count = 0}
        by_quality[quality] = row
        rows[#rows + 1] = row
      end
      local row = by_quality[quality]
      row.count = row.count + item.count
    end
  end
  return rows
end

local function deposits(surface)
  local rows = {}
  for name, count in pairs(surface.get_resource_counts()) do
    if #rows >= 512 then return nil end
    rows[#rows + 1] = {name = name, count = count}
  end
  return rows
end

-- A failed measurement is different from an empty inventory. Never
-- truncate a measurement and present a partial total as complete.
local function measure(budget, read, arg)
  if budget.rows == 0 then return nil end
  local ok, rows = pcall(read, arg)
  if not ok or not rows or #rows > budget.rows then return nil end
  budget.rows = budget.rows - #rows
  return rows
end

local function statistics(tick)
  local data = {stats_tick = tick, research = {}, areas = {}, scopes = {}}
  local budget = {left = 1024, rows = 512}
  local measured = {}
  for _, force in pairs(game.forces) do
    if force.name == "player" or #force.players > 0 then
      data.research[#data.research + 1] = research(force)
      local surfaces = {}
      data.scopes[force.name] = surfaces
      local networks = force.logistic_networks
      for _, surface in pairs(game.surfaces) do
        if #data.areas >= 32 then return nil end
        surfaces[surface.name] = true
        local area = {force = force.name, surface = surface.name, flows = {}, chart = chart(force, surface)}
        if not flows(area, "item", force.get_item_production_statistics(surface), budget)
          or not flows(area, "fluid", force.get_fluid_production_statistics(surface), budget) then
          return nil
        end
        area.stock = measure(budget, stock, networks[surface.name] or {})
        -- Surface totals include generated deposits outside the charted map.
        if not measured[surface.name] then
          measured[surface.name] = true
          area.deposits = measure(budget, deposits, surface)
        end
        data.areas[#data.areas + 1] = area
      end
    end
  end
  return data
end

-- A newly reached force or surface must already have an area in this frame.
-- Only invalidate a successful sample. A failed scan still waits for its interval.
local function missing_area()
  if not cache then return false end
  for _, p in pairs(game.connected_players) do
    local surfaces = cache.scopes[p.force.name]
    if not surfaces or not surfaces[p.physical_surface.name] then return true end
  end
  return false
end

local function snapshot(event)
  local oversized = #game.connected_players > 256
  if cache == nil or event.tick % 600 == 0 or (not oversized and missing_area()) then
    -- nil means unsampled. Mark failure before scanning so a thrown error
    -- also suppresses retries and stale results until the next statistics tick.
    cache = false
    cache = statistics(event.tick) or false
  end
  if not cache or oversized then return nil end
  local players = {}
  for _, p in pairs(game.connected_players) do
    local pos = p.physical_position
    players[#players + 1] = {
      name = p.name, force = p.force.name, surface = p.physical_surface.name,
      x = pos.x, y = pos.y
    }
  end
  local mods, count = {}, 0
  for name, version in pairs(script.active_mods) do
    if name ~= "core" then
      count = count + 1
      if count > 512 then mods = nil break end
      mods[name] = version
    end
  end
  local report = {
    mods = mods,
    schema = 1, world = tostring(game.default_map_gen_settings.seed),
    tick = event.tick, sequence = event.tick / 120, stats_tick = cache.stats_tick,
    players = players, research = cache.research, areas = cache.areas
  }
  local json = helpers.table_to_json(report)
  if #json > max_json_bytes then
    -- Preserve core telemetry even if optional measurements exceed the frame.
    report.mods = nil
    for _, area in pairs(cache.areas) do area.stock, area.deposits = nil, nil end
    json = helpers.table_to_json(report)
  end
  return json
end

script.on_nth_tick(120, function(event)
  local ok, json = pcall(snapshot, event)
  if not ok or not json or #json > max_json_bytes then
    json = '{"schema":1,"unavailable":true}'
  end
  helpers.write_file(filename, json .. "\n", false, 0)
end)
