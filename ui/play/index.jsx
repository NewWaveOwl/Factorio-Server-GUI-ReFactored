import 'regenerator-runtime';
import React, {useEffect, useState} from 'react';
import {createRoot} from 'react-dom/client';
import World from './World';
import {latest, selectedSave, startAll} from './saves.mjs';
import {readServerList} from './servers.mjs';
import './play.scss';

async function api(route, body) {
    const response = await fetch('/api/play/' + route, body ? {
        method: 'POST', headers: {'Content-Type':'application/json', 'X-FSM-Play':'1'},
        body: JSON.stringify(body)
    } : {cache:'no-store'});
    if (!response.ok) {
        const error = new Error(route === 'login' ? 'Check your administrator credentials.' : await response.text());
        error.status = response.status;
        throw error;
    }
    return response.headers.get('content-type')?.includes('image/png') ? response.blob() : response.json();
}

const ruleFields = [
    ['max_players', 'Player limit', 0, 65535, '0 allows any number of players'],
    ['afk_autokick_interval', 'Idle kick (minutes)', 0, 10080, '0 lets idle players stay'],
    ['autosave_interval', 'Autosave every (minutes)', 1, 1440],
    ['autosave_slots', 'Autosave slots', 1, 100],
];

function Settings({game, run, admin, supported}) {
    const [rules,setRules] = useState(game.rules);
    const [memory,setMemory] = useState(game.memory_mib);
    return <>
        {game.running && <p>Save and stop this game before applying changes.</p>}
        {rules && <form onSubmit={e => {e.preventDefault(); run({action:'settings', rules});}}>
            <div className="line">{ruleFields.map(([id,label,min,max,hint]) =>
                <label key={id}>{label}<input type="number" required min={min} max={max} value={rules[id]}
                    onChange={e => setRules({...rules,[id]:e.target.value === '' ? '' : +e.target.value})}/>
                    <small>{hint}</small></label>)}</div>
            <div className="row"><label><input type="checkbox" checked={rules.auto_pause}
                onChange={e => setRules({...rules,auto_pause:e.target.checked})}/> Pause when empty</label>
                <button className="good" disabled={game.running}>Save settings</button></div>
        </form>}
        {admin && <form className="inset" onSubmit={e => {e.preventDefault();run({action:'memory',memory_mib:+memory});}}>
            <h3>Server memory</h3>
            {supported ? <>
                <div className="row"><label>Process cap (MiB)<input type="number" required min={+memory ? 512 : 0} max={1048576}
                    value={memory} onChange={e => setMemory(e.target.value)}/></label>
                    <button disabled={game.running}>Apply cap</button></div>
                <p>0 inherits host limits. A lower host cap still applies. This limits committed memory and does not reserve RAM. Too little can stop the game.</p>
            </> : <p>Per-server caps require 64-bit Windows.</p>}
        </form>}
    </>;
}

const modes = {private:'Private dashboard', admins:'VPN · Admin password required', everyone:'VPN · Everyone can play and edit'};
function Access({session, apply}) {
    const [policy,setPolicy] = useState(session.policy);
    const nic = session.adapters.find(a => a.name === policy.adapter);
    const ready = nic?.up && nic.addresses.length > 0;
    const url = ready ? 'http://' + nic.addresses[0] + (location.port ? ':'+location.port : '') + '/play' : '';
    return <form onSubmit={e => {
        e.preventDefault();
        if (policy.mode !== 'everyone' || window.confirm('Let every matching VPN peer change gameplay settings, create maps and start or stop individual games?')) apply(policy);
    }}>
        <h3>VPN access</h3>
        <div className="line">
            <label>Network adapter<select value={policy.adapter} onChange={e => setPolicy({...policy,adapter:e.target.value})}>
                {!nic && <option>{policy.adapter}</option>}
                {session.adapters.map(a => <option key={a.name} value={a.name}>{a.name}</option>)}
            </select><small>{ready ? 'Adapter up · '+nic.addresses.join(', ') : 'Adapter unavailable'}</small></label>
            <label>Allowed IPv4 network<input required value={policy.network} onChange={e => setPolicy({...policy,network:e.target.value})}/>
                <small>Use /32 to limit access to one peer.</small></label>
        </div>
        <label>Who can use the game controls?<select value={policy.mode} onChange={e => setPolicy({...policy,mode:e.target.value})}>
            {Object.entries(modes).map(([id,label]) => <option value={id} key={id}>{label}</option>)}
        </select></label>
        {policy.mode === 'private' && session.admin_ip_configured && <p>Only the trusted admin PC and this host can access the manager.</p>}
        {policy.mode !== 'private' && <p>Scope includes every reachable peer in the selected range, across all networks on this adapter. The adapter cannot verify membership in a named VPN group. Restrict the host firewall too.</p>}
        {policy.mode === 'everyone' && <p className="caution">No password for individual game controls. Memory, bulk actions and access changes still require an admin.</p>}
        <div className="row"><span>Active · {modes[session.policy.mode]}</span>
            <button className="good" disabled={policy.mode !== 'private' && (!ready || !session.admin_ip_configured)}>Apply access</button></div>
        {url && session.admin_ip_configured && policy.mode !== 'private' && <div className="inset"><label>Player link<input readOnly onFocus={e => e.target.select()} value={url}/></label>
            <small>Use after applying access and allowing the dashboard port through the VPN firewall.</small></div>}
    </form>;
}

function Game({game,session,supported,run,save,setSelected}) {
    const [tab,setTab] = useState('Play');
    const saves = game.saves || [];
    const status = game.running ? game.ready ? 'Running' : 'Waiting for RCON' : 'Stopped';
    const bound = game.bind_ip && !['0.0.0.0', '::'].includes(game.bind_ip);
    const host = bound ? game.bind_ip : (session.vpn.up && session.vpn.addresses[0] || location.hostname);
    const address = (host.includes(':') ? '[' + host + ']' : host) + ':' + game.port;
    return <>
        <header><h2>{game.name}</h2><span className={'status '+(game.ready?'online':'')}>{status}</span></header>
        <div className="tabs">{['Play','New map','Settings'].map(id =>
            <button key={id} aria-pressed={id === tab} onClick={() => setTab(id)}>{id}</button>)}</div>
        <div className="surface">
            {tab === 'Play' && <>
                <div className="line">
                    <label>Connection address<input readOnly value={address} onFocus={e => e.target.select()}/></label>
                    <label>Memory cap<input readOnly value={game.memory_mib ? game.memory_mib+' MiB' : 'Host default'}/></label>
                </div>
                <div className="row"><h3>Saved worlds</h3><small>Factorio {game.version}</small></div>
                <div className="worlds">
                    {!saves.length && <p>No saves yet. Create a map to start this server.</p>}
                    {!!saves.length && <button disabled={game.running} aria-pressed={save===latest} onClick={() => setSelected(latest)}>Load latest <small>{saves[0].name}</small></button>}
                    {saves.map(s => <button disabled={game.running} key={s.name} aria-pressed={save===s.name} onClick={() => setSelected(s.name)}>
                        {s.name.replace(/\.zip$/i,'')}<small>{new Date(s.last_mod).toLocaleString()} · {(s.size/1048576).toFixed(1)} MiB</small>
                    </button>)}
                </div>
                <div className="row end">
                    <button onClick={() => setTab('New map')}>New map</button>
                    {game.running ? <button disabled={!game.ready} className="danger" onClick={() => {
                        if (window.confirm('Save and stop '+game.name+'? Connected players will be disconnected.')) run({action:'stop'});
                    }}>Save &amp; stop</button> :
                    <button disabled={!saves.length} className="good" onClick={() => run({action:'start',save})}>Start server</button>}
                </div>
            </>}
            {tab === 'Settings' && <Settings game={game} run={run} admin={session.admin} supported={supported}/>}
            {tab === 'New map' && <World game={game} run={run} choose={name => {setSelected(name);setTab('Play');}}/>}
        </div>
    </>;
}

function Play() {
    const [session,setSession]=useState(null);
    const [games,setGames]=useState([]);
    const [listStatus,setListStatus]=useState('Loading servers…');
    const [selections,setSelections]=useState({});
    const [supported,setSupported]=useState(false);
    const [id,setID]=useState('');
    const [access,setAccess]=useState(false);
    const [signIn,setSignIn]=useState(false);
    const [busy,setBusy]=useState('');
    const [notice,setNotice]=useState(null);
    const [offline,setOffline]=useState('');
    const game=games.find(g=>g.id===id) || games[0];
    useEffect(()=>{
        if(busy) return;
        let cancelled=false;
        let timer;
        async function refresh() {
            try {
                const state=await api('session');
                if(cancelled) return;
                setSession(state);
                setOffline('');
                if(!state.can_play) {
                    setGames([]);
                    setListStatus('Loading servers…');
                    return;
                }
                const {result,status}=await readServerList(api);
                if(cancelled) return;
                setListStatus(status);
                if(result) {
                    setGames(result.servers);
                    setSupported(result.memory_supported);
                }
            } catch(e) {
                if(!cancelled) {setOffline(e.message);setSession(null);setGames([]);setListStatus('Loading servers…');}
            } finally {
                if(!cancelled) timer=setTimeout(refresh,5000);
            }
        }
        refresh();
        return ()=>{cancelled=true;clearTimeout(timer);};
    },[busy]);
    async function request(route,data,after){
        setBusy(data.action || route);
        setNotice(null);
        try {
            const response=await api(route,data);
            if(after) after(response);
            if(route==='login' || route==='logout'){
                setSelections({});
                const state=await api('session');
                setSession(state);
                setOffline('');
                setGames([]);
                setListStatus('Loading servers…');
                if(route==='login' && !state.admin) throw new Error('Administrator account required.');
                setSignIn(false);setAccess(false);
            } else if(response.failed?.length) throw new Error('Could not change: '+response.failed.join(', '));
            else {
                const messages={create:'Map created. Select Start server to play.',preview:'Preview generated.',settings:'Settings saved.',memory:'Memory cap saved.',access:'Access policy saved.',start:'Starting game…',stop:'Shutdown requested.'};
                setNotice({message:messages[data.action || route] || 'Server commands sent.'});
            }
        } catch(e){setNotice({error:true,message:e.message});}
        finally{setBusy('');}
    }
    const run=(data,after)=>request('action',{id:game?.id,...data},after);
    const online=session?.vpn?.up && !!session.vpn.addresses.length;
    function all(start){
        if(window.confirm(start?'Start every stopped server with its selected save?':'Save and stop every running server? This disconnects all players.')) {
            request('action', start ? startAll(games, selections) : {action:'stop_all'});
        }
    }
    return <main>
        <header className="top"><h1><span>⚙</span> Game controls</h1><div className="grooves"/>
            {session?.owner && <a href="/">Manager</a>}
            {session?.can_play && <button disabled={!!busy} onClick={()=>session.admin ? request('logout',{}) : setSignIn(!signIn)}>
                {session.admin?'Sign out':signIn?'Back':'Admin sign in'}</button>}
        </header>
        <div role="status">
            {session?.admin && session.admin_ip_configured === false && <p className="caution">
                FSM_ADMIN_IP is unset. In private mode, anyone who can reach the manager can open its sign-in page.
                Authentication still applies. Set FSM_ADMIN_IP to your trusted PC’s address and restart the manager to restrict access and enable VPN sharing.
            </p>}
            {offline && <p className="warn">Dashboard unavailable. {offline}</p>}
            {session?.can_play && listStatus && <p className="notice">{listStatus}</p>}
            {busy && <p className="notice">Working on {busy.replaceAll('_',' ')}…</p>}
            {notice && <p className={notice.error?'warn':'notice'}>{notice.message}</p>}
        </div>
        {!session && !offline && <p>Connecting…</p>}
        {session && <fieldset disabled={!!busy}>
            {!session.can_play || signIn ? <form className="login surface" onSubmit={e=>{
                e.preventDefault();request('login',Object.fromEntries(new FormData(e.target)));
            }}>
                <h2>Administrator sign in</h2>
                <label>Username<input name="username" defaultValue="admin" autoComplete="username" required/></label>
                <label>Password<input type="password" name="password" autoComplete="current-password" required/></label>
                <button className="good">Sign in</button>
            </form> : <div className="console">
                <aside>
                    <div className="adapter">
                        <div className="row"><b>{session.vpn.name}</b><span className={'lamp '+(online?'on':'')}/></div>
                        <small>{online?'Adapter up · '+session.vpn.addresses[0]:'Adapter offline or missing'}</small>
                        {session.owner && <button aria-pressed={access} onClick={()=>setAccess(!access)}>{access?'Back to games':'VPN access'}</button>}
                    </div>
                    <h3>Servers · {games.filter(g=>g.running).length}/{games.length} live</h3>
                    <nav>{games.map(g=><button key={g.id} aria-pressed={!access && game?.id===g.id} onClick={()=>{setID(g.id);setAccess(false);setNotice(null);}}>
                        <span className={'lamp '+(g.ready?'on':g.running?'pending':'')}/>{g.name}</button>)}</nav>
                    {session.admin && <div className="fleet">
                        <button disabled={!games.some(g=>!g.running)} onClick={()=>all(true)}>Start all</button>
                        <button disabled={!games.some(g=>g.running)} onClick={()=>all(false)}>Stop all</button>
                    </div>}
                </aside>
                <section>{access && session.owner ?
                    <div className="surface"><Access session={session} apply={p=>request('access',p)}/></div> :
                    game ? <Game key={game.id} game={game} session={session} supported={supported} run={run}
                        save={selectedSave(game, selections)} setSelected={name => setSelections(prev => ({...prev, [game.id]:name}))}/> :
                        !listStatus && <p>No servers yet. Ask an administrator to create one in the manager.</p>}</section>
            </div>}
        </fieldset>}
    </main>;
}
createRoot(document.getElementById('app')).render(<Play/>);
