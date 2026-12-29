import React, {useEffect, useState} from 'react';

const resources = ['iron-ore', 'copper-ore', 'stone', 'coal', 'uranium-ore', 'crude-oil'];
const terrain = ['water', 'trees'];
const seed = () => Math.floor(Math.random() * 4294967296);
const scale = [0, .17, .25, .33, .5, .67, .75, 1, 1.33, 1.5, 2, 3, 4, 6];

function defaults(preset) {
    const controls = {};
    for (const name of [...resources, ...terrain, 'enemy-base']) {
        controls[name] = {frequency: 1, size: 1};
        if (resources.includes(name)) {
            controls[name].richness = preset === 'Rich deposits' ? 2 : 1;
            if (preset === 'Distant patches') Object.assign(controls[name], {frequency: .33, size: 3});
        }
    }
    return {autoplace_controls: controls, starting_area: 1, peaceful_mode: false, width: 0, height: 0};
}

function Slider({label, value, change, min=0}) {
    return <label className="scale">
        <input type="range" aria-label={label} value={scale.indexOf(value)} min={min} max={scale.length - 1}
               onChange={e => change(scale[+e.target.value])}/>
        <output>{Math.round(value * 100)}%</output>
    </label>;
}

function Sliders({items, controls, change}) {
    const fields = ['frequency', 'size'];
    if (items === resources) fields.push('richness');
    return <div className="matrix" style={{'--columns': fields.length}}>
        <span/>{fields.map(field => <small key={field}>{field}</small>)}
        {items.map(item => <React.Fragment key={item}>
            <b><i className={'ore ore-' + item}/>{item.replaceAll('-', ' ')}</b>
            {fields.map(field => <Slider key={field} label={item + ' ' + field}
                value={controls[item][field]} min={field === 'richness' ? 1 : 0}
                change={v => change({...controls, [item]: {...controls[item], [field]: v}})}/>)}
        </React.Fragment>)}
    </div>;
}

export default function World({game, run, choose}) {
    const [name, setName] = useState('');
    const [preset, setPreset] = useState('Default');
    const [options, setOptions] = useState(() => ({...defaults('Default'), seed: seed()}));
    const [section, setSection] = useState('Resources');
    const [preview, setPreview] = useState('');
    useEffect(() => () => {if (preview) URL.revokeObjectURL(preview);}, [preview]);
    function patch(fields) {
        setPreview('');
        setOptions(old => ({...old, ...fields}));
    }
    function reset(value) {
        setPreset(value);
        patch(defaults(value));
    }
    function generate(isPreview) {
        const save = name.trim() || 'Preview';
        run({action: isPreview ? 'preview' : 'create', world: options, save}, data => {
            if (isPreview) setPreview(URL.createObjectURL(data));
            else choose(save.replace(/\.zip$/i, '') + '.zip');
        });
    }
    return <form onSubmit={e => {e.preventDefault(); generate(false);}}>
        <div className="line">
            <label>Map name<input placeholder="New world" required maxLength={90}
                value={name} onChange={e => setName(e.target.value)}/></label>
            <label>Seed<span className="seed"><input type="number" min="0" max="4294967295"
                required value={options.seed ?? ''} onChange={e => patch({seed:e.target.value === '' ? null : +e.target.value})}/>
                <button type="button" title="Random seed" aria-label="Random seed" onClick={() => patch({seed: seed()})}>⚄</button></span></label>
        </div>
        <div className="row presets">
            <select aria-label="Resource preset" value={preset} onChange={e => reset(e.target.value)}>
                {['Default','Rich deposits','Distant patches'].map(p => <option key={p}>{p}</option>)}
            </select>
            <button type="button" onClick={() => reset(preset)}>↺ Reset</button>
        </div>
        <div className="tabs sub">{['Resources','Terrain','Enemies','Advanced'].map(tab =>
            <button type="button" key={tab} aria-pressed={section === tab} onClick={() => setSection(tab)}>{tab}</button>)}</div>
        {section !== 'Advanced' && <Sliders items={section === 'Resources' ? resources : section === 'Terrain' ? terrain : ['enemy-base']}
            controls={options.autoplace_controls} change={autoplace_controls => patch({autoplace_controls})}/>}
        {section === 'Enemies' && <div className="inset">
            <div className="row">Starting area <Slider label="Starting area" min={1} value={options.starting_area} change={starting_area => patch({starting_area})}/></div>
            <label><input type="checkbox" checked={options.peaceful_mode} onChange={e => patch({peaceful_mode:e.target.checked})}/> Peaceful mode</label>
        </div>}
        {section === 'Advanced' && <div className="inset">
            <div className="line">{['width','height'].map(key => <label key={key}>Map {key}
                <input type="number" min={0} max={2000000} value={options[key]} onChange={e => patch({[key]: +e.target.value})}/></label>)}</div>
            <p>Use 0 for an infinite dimension, or enter at least 64 tiles.</p>
        </div>}
        {preview && <figure><img src={preview} alt="Generated Factorio map preview"/><figcaption>Seed {options.seed} · {game.name}</figcaption></figure>}
        <p>{game.running ? 'Stop this server before generating a preview or creating a map.' :
            'Uses this server’s installed mods. Creating a new save keeps all existing worlds.'}</p>
        <div className="row end">
            <button type="button" disabled={game.running || options.seed == null} onClick={() => generate(true)}>Preview</button>
            <button className="good" disabled={game.running || !name.trim()}>Create map</button>
        </div>
    </form>;
}
