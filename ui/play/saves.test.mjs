import assert from 'node:assert/strict';
import test from 'node:test';
import {selectedSave, startAll} from './saves.mjs';

const game = {id: '1', selected: 'old.zip', saves: [{name: 'new.zip'}, {name: 'old.zip'}]};

test('Load latest overrides an existing persisted world', () => {
    assert.equal(selectedSave(game, {}), 'old.zip');
    assert.equal(selectedSave(game, {'1': 'Load Latest'}), 'Load Latest');
});

test('running games show the server choice even after a different local selection', () => {
    const running = {...game, running: true};
    assert.equal(selectedSave(running, {'1': 'new.zip'}), 'old.zip');
    assert.equal(selectedSave(running, {'1': 'Load Latest'}), 'old.zip');
    assert.equal(selectedSave({...running, selected: 'Load Latest'}, {'1': 'new.zip'}), 'Load Latest');
    assert.equal(selectedSave(game, {'1': 'new.zip'}), 'new.zip');
});

test('Start all uses the highlighted choice on each stopped server', () => {
    const games = [game, {...game, id: '2'}, {...game, id: '3'}, {...game, id: '4', running: true}];
    const choices = {'1': 'new.zip', '2': 'Load Latest'};
    assert.deepEqual(startAll(games, choices), {
        action: 'start_all',
        saves: {'1': 'new.zip', '2': 'Load Latest', '3': 'old.zip'},
    });
});

test('after a refresh, missing saves fall back consistently in both controls', () => {
    const choices = {'1': 'removed.zip'};
    assert.equal(selectedSave(game, choices), 'old.zip');
    const updated = {...game, saves: [{name: 'new.zip'}]};
    assert.equal(selectedSave(updated, choices), 'Load Latest');
    assert.equal(startAll([updated], choices).saves['1'], 'Load Latest');
});
