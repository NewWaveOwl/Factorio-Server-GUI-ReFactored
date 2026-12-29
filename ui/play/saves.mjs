export const latest = 'Load Latest';

export function selectedSave(game, selections) {
    const exists = name => game.saves?.some(save => save.name === name);
    const selected = game.running ? game.selected : selections[game.id];
    if (selected === latest || exists(selected)) return selected;
    return exists(game.selected) ? game.selected : latest;
}

export function startAll(games, selections) {
    const stopped = games.filter(game => !game.running);
    const saves = Object.fromEntries(stopped.map(game => [game.id, selectedSave(game, selections)]));
    return {action: 'start_all', saves};
}
