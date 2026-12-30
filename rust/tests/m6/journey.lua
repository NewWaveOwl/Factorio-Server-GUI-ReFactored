-- Test-only multiplayer fixture. Use a disposable base world and one test client.
script.on_event(defines.events.on_player_joined_game, function(event)
  storage.pilot = event.player_index
  storage.start = event.tick
  storage.stage = "joined"
  local f = game.get_player(event.player_index).force
  local tech = f.technologies["logistics"]
  for _, prerequisite in pairs(tech.prerequisites) do prerequisite.researched = true end
  tech.enabled = true
  f.enable_research()
  f.add_research(tech)
  log("M6 joined")
end)

script.on_event(defines.events.on_player_respawned, function()
  storage.stage = "respawned"
  log("M6 respawned")
end)

local function travel(p)
  local s = game.create_surface("m6-lab", {width=512, height=512})
  s.request_to_generate_chunks({0, 0}, 5)
  s.force_generate_chunk_requests()
  local pos = assert(s.find_non_colliding_position("character", {-16, 32}, 60, 1))
  assert(p.teleport(pos, s))
  log("M6 travel " .. helpers.table_to_json{
    tick=game.tick, surface=s.name, force=p.force.name, name=p.name
  })
  p.force.chart(s, {{-160,-160},{160,160}})
  storage.stage = "away"
end

script.on_nth_tick(60, function(event)
  if not storage.pilot then return end
  local p = game.get_player(storage.pilot)
  if not p.connected then return end
  local elapsed = event.tick - storage.start
  if p.controller_type == defines.controllers.cutscene then p.exit_cutscene() end
  -- Move just after a scheduled sample to exercise cache invalidation.
  if storage.stage == "joined" and elapsed >= 1200 and event.tick % 600 == 60 then
    travel(p)
  elseif storage.stage == "away" and elapsed >= 3000 then
    storage.stage = "dead"
    p.character.die()
  elseif storage.stage == "dead" and p.ticks_to_respawn then
    p.ticks_to_respawn = nil
  end
  local f, s = p.force, p.physical_surface
  local items = f.get_item_production_statistics(s)
  local fluids = f.get_fluid_production_statistics(s)
  if event.tick % 600 == 0 then
    local pos = p.physical_position
    local x, y = math.floor(pos.x / 8)*8, math.floor(pos.y / 8)*8
    log("M6 reference " .. helpers.table_to_json{
      tick=event.tick, stage=storage.stage, surface=s.name, x=pos.x, y=pos.y,
      center=s.get_tile(x,y).prototype.fluid and "~" or ".",
      made=items.get_input_count("iron-plate"), used=items.get_output_count("iron-plate"),
      water=fluids.get_input_count("water"), iron=s.get_resource_counts()["iron-ore"],
      research=f.current_research and f.current_research.name
    })
  end
  items.on_flow("iron-plate",10)
  items.on_flow("iron-plate",-4)
  fluids.on_flow("water",20)
end)
