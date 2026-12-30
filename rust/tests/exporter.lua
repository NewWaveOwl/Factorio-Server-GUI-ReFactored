-- Exercise the shipped control script with the small part of Factorio's API it reads.
local sample, frame, output
local tech = {name = "mining-productivity-4", level = 4, research_unit_ingredients = {}}
local force = {
  name = "player", logistic_networks = {}, current_research = tech, research_progress = 0,
  research_queue = {tech, tech, tech}, connected_players = {},
  get_spawn_position = function() return {x = 0, y = 0} end,
  is_chunk_charted = function() return false end
}
local scans = 0
local function counters() return {input_counts = {}, output_counts = {}} end
force.get_item_production_statistics = function()
  scans = scans + 1
  return counters()
end
force.get_fluid_production_statistics = counters
game = {forces = {force}, surfaces = {{name = "nauvis"}}, connected_players = {},
        default_map_gen_settings = {seed = 42}}
script = {active_mods={base="2.1.28"}, on_nth_tick = function(n, callback)
  assert(n == 120)
  sample = callback
end}
helpers = {
  table_to_json = function(value) frame = value return "frame" end,
  write_file = function(_, text, append, player)
    assert(not append and player == 0)
    output = text
  end
}
dofile("factorio-mod/fsm-telemetry_0.2.0/control.lua")
game.surfaces[1].get_resource_counts = function() return {["uranium-ore"]=6000, ["alien-ore"]=42} end
force.logistic_networks.nauvis = {
  {get_contents=function() return {{name="mod-plate",quality="rare",count=11}} end},
  {get_contents=function() return {{name="mod-plate",quality="rare",count=2},
     {name="mod-plate",quality="normal",count=1}} end}
}
sample{tick = 120}
local area = frame.areas[1]
assert(#area.stock == 2 and area.stock[1].count == 13 and area.stock[2].count == 1)
assert(#area.deposits == 2)
force.logistic_networks.nauvis[1].get_contents = function() error("missing stock") end
game.surfaces[1].get_resource_counts = function() return {} end
sample{tick = 600}
assert(frame.areas[1].stock == nil and #frame.areas[1].deposits == 0)
local queue = frame.research[1].queue
assert(#queue == 2 and queue[1] == tech.name and queue[2] == tech.name,
       "only the active level should be omitted")

for i = 2, 33 do game.surfaces[i] = {name = "trial-" .. i} end
scans = 0
sample{tick = 600}
local first = scans
for tick = 720, 1080, 120 do
  sample{tick = tick}
  assert(output:find('"unavailable":true', 1, true))
  assert(scans == first, "unsupported worlds must wait for the next statistics tick")
end
game.surfaces = {game.surfaces[1]}
sample{tick = 1200}
assert(frame.stats_tick == 1200 and scans == first + 1)

-- Exceptions must also invalidate a previously successful cache.
local read = force.get_item_production_statistics
force.get_item_production_statistics = function() error("test error") end
sample{tick = 1800}
force.get_item_production_statistics = read
sample{tick = 1920}
assert(output:find('"unavailable":true', 1, true))
sample{tick = 2400}
assert(frame.stats_tick == 2400)

-- Travel can precede the scheduled statistics tick by up to eight seconds.
local orbit = {name = "orbit", get_resource_counts = function() return {} end}
local pilot = {name = "Pilot", physical_position = {x = -16, y = 32},
               physical_surface = orbit, force = force}
game.surfaces[2] = orbit
game.connected_players = {pilot}
force.connected_players = {pilot}
sample{tick = 2520}
assert(frame.stats_tick == 2520 and #frame.areas == 2 and frame.players[1].surface == "orbit")
assert(frame.areas[2].chart.x == -80 and frame.areas[2].chart.y == -32)
sample{tick = 2640}
assert(frame.stats_tick == 2520, "a known scope should reuse statistics")
game.connected_players, force.connected_players, game.surfaces[2] = {}, {}, nil

-- The reader caps the entire newline-terminated file at 256 KiB.
local function boundary(full, core, expected)
  local calls = 0
  helpers.table_to_json = function(value)
    calls = calls + 1
    if calls == 1 then
      assert(value.mods and value.areas[1].deposits)
      return string.rep("x", full)
    end
    assert(not value.mods and not value.areas[1].deposits)
    return string.rep("y", core)
  end
  sample{tick = 3000}
  assert(output == expected .. "\n" and #output <= 262144, "incorrect frame size for " .. full)
end
boundary(262143, 0, string.rep("x", 262143))
boundary(262144, 12, string.rep("y", 12))
boundary(262145, 262143, string.rep("y", 262143))
boundary(262145, 262144, '{"schema":1,"unavailable":true}')
