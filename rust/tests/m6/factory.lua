-- Test-only workload for a disposable SE + K2 server. Never distribute with the exporter.
local function build()
  local s = game.surfaces[1]
  s.request_to_generate_chunks({0, 0}, 32)
  s.force_generate_chunk_requests()
  local chunks = 0
  for _ in s.get_chunks() do chunks = chunks + 1 end
  local force = game.forces.player
  force.chart(s, {{-768, -768}, {768, 768}})
  local function place(name, x, y)
    return assert(s.create_entity{name=name, position={x+0.5,y+0.5}, force=force,
      direction=defines.direction.north, create_build_effect_smoke=false})
  end
  -- Rows of working inserters with an inexhaustible source and sink.
  for y = -96, 93, 3 do
    for x = -96, 95 do
      local source = place("infinity-chest", x, y)
      source.set_infinity_container_filter(1, {name="iron-plate", count=50, mode="at-least"})
      place("fast-inserter", x, y+1)
      place("infinity-chest", x, y+2).remove_unfiltered_items = true
    end
  end
  for x = -96, 95, 8 do
    for y = -96, 95, 8 do
      place("substation", x, y)
    end
  end
  local power = place("electric-energy-interface", 0, 0)
  power.electric_buffer_size = 1000000000
  power.power_production = 1000000000
  power.energy = 1000000000
  storage.ready = game.tick
  log("M6 chunks " .. chunks)
end

script.on_nth_tick(600, function()
  if not storage.ready then build() return end
  if storage.saved and game.tick % 36000 ~= 0 then return end
  local active, working = 0, 0
  for _, entity in pairs(game.surfaces[1].find_entities_filtered{name="fast-inserter"}) do
    if entity.status == defines.entity_status.working then working = working + 1 end
    if entity.held_stack.valid_for_read then active = active + 1 end
  end
  log("M6 carrying " .. active .. " working " .. working)
  if not storage.saved and working > 10000 and game.tick - storage.ready >= 1200 then
    storage.saved = true
    game.server_save("Fixture")
  end
end)
