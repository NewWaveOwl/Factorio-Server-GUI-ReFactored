-- This suffix runs only in the disposable benchmark copy. Read the loaded
-- save before simulation starts, even when no players are connected.
script.on_nth_tick(120, nil)

-- Draw at tile resolution around spawn, within the same charted area.
-- Entity types work with modded prototypes without relying on item names.
local function layout(area)
  local chart = area.chart
  if not chart.cells:find("[.~]") then return nil end
  local force, surface = game.forces[area.force], game.surfaces[area.surface]
  local left, top = chart.x - 4, chart.y - 4
  local cells = {}
  for y = 0, 135 do
    for x = 0, 135 do
      local u, v = left + x, top + y
      local chunk = {math.floor(u / 32), math.floor(v / 32)}
      local cell = "?"
      if force.is_chunk_charted(surface, chunk) and surface.is_chunk_generated(chunk) then
        cell = surface.get_tile(u, v).prototype.fluid and "~" or "."
      end
      cells[#cells + 1] = cell
    end
  end
  local types = {
    ["transport-belt"]="b", ["underground-belt"]="b", splitter="b", inserter="b",
    ["assembling-machine"]="m", furnace="m", ["mining-drill"]="m", lab="m",
    ["electric-pole"]="p", boiler="p", generator="p", ["solar-panel"]="p", accumulator="p"
  }
  for _, e in pairs(surface.find_entities_filtered{
    area={{left, top}, {left+136, top+136}}, force=force
  }) do
    local kind = types[e.type]
    if kind then
      local x, y = math.floor(e.position.x)-left, math.floor(e.position.y)-top
      local i = y * 136 + x + 1
      if x >= 0 and x < 136 and y >= 0 and y < 136 and cells[i] ~= "?" then
        cells[i] = kind
      end
    end
  end
  return table.concat(cells)
end

script.on_init(function()
  local raw = snapshot({tick = game.tick})
  if not raw then return end
  local data = helpers.json_to_table(raw)
  data.sequence = 1
  data.players = {}
  local remaining = math.min(4, math.floor((max_json_bytes - #raw) / (136 * 136 + 32)))
  for _, area in pairs(data.areas) do
    if remaining <= 0 then break end
    local ok, cells = pcall(layout, area)
    if ok and cells then
      area.chart.layout = cells
      remaining = remaining - 1
    end
  end
  helpers.write_file("fsm-save-report.json", helpers.table_to_json(data) .. "\n", false)
end)
