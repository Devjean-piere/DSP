import subprocess
import json
import sys
import time
from typing import TextIO






conf = {
    "dry_run": False,
    "verbos": False
}


class LoggerStd:
    def __init__(self, is_debug: bool):
        self.is_debug = is_debug
        self.o_std = sys.stdout

        sys.stdout = self

    def write(self, message):
        if self.is_debug:
            return self.o_std.write(message)
        return len(message)

    def flush(self):
        self.o_std.flush()
        
    def delete(self):
        sys.stdout = self.o_std

def o_print(message):
    print(message, file=LOGGER.o_std)


def fill_conf():
    import sys, getopt

    opts, args = getopt.getopt(
        sys.argv[1:],
        "dv",
        ["dry-run", "verbos"]
    )

    for opt, values in opts:
        if opt in ("-d", "--dry-run"):
            conf["dry_run"] = True
        elif opt in ("-v", "--verbos"):
            conf["verbos"] = True

input_names = ["in", "playback"]
output_names = ["out", "capture", "monitor"]

def get_port_direction(name):
    for prefix in input_names:
        if name.startswith(prefix):
            return "input"

    for prefix in output_names:
        if name.startswith(prefix):
            return "output"

    return None


def get_graph():
    res = subprocess.run(["pw-dump"], capture_output=True, text=True, check=True)
    out = json.loads(res.stdout)
    
    links = {}
    nodes = {}
    ports = {}
    default = {}
    
    for node in [v for v in out if v["type"] == "PipeWire:Interface:Node"]:
        nodes[node["id"]] =  node["info"]["props"]["node.name"]
        
    for port in [v for v in out if v["type"] == "PipeWire:Interface:Port"]:
        node_id =port["info"]["props"]["node.id"]
        ports[port["id"]] = {
            "node_name": nodes.get(node_id),
            "node_id": node_id,
            "name": port["info"]["props"]["port.name"]
            }
    
    for link in [v for v in out if v["type"] == "PipeWire:Interface:Link"]:
        props = link["info"]["props"]
        
        input_node_name = nodes.get(props["link.input.node"])
        output_node_name = nodes.get(props["link.output.node"])
        
        links[link["id"]] = {
            "input_node_name": input_node_name,
            "output_node_name": output_node_name
        }
    
    
    for meta in [v for v in out if v["type"] == "PipeWire:Interface:Metadata"]:
        if meta.get("props", {}).get("metadata.name",{}) == "default":
            node_name = [v for v in meta["metadata"] if v["key"] == "default.audio.sink"][0]["value"]["name"]
            node_id = [n for n, v in nodes.items() if v == node_name][0]
            node_ports = [(n, v["name"]) for n, v in ports.items() if v["node_id"] == node_id and v["name"].startswith("playback")]
            
            
            default["node_name"] = node_name
            default["node_id"] = node_id
            default["ports"] = [{"name": a, "id": b} for a, b in node_ports]
            
    
    return {
        "default": default,
        "links": links,
        "nodes": nodes,
        "ports": ports,
    }


def connect(i, o):
    print(f"Conecting {i} with {o}")
    if not conf["dry_run"]:
        subprocess.run(["pw-link", str(i), str(o)])
    


def connect_nodes(source, target):
    graph = get_graph()

    source_id = next(
        (n for n, v in graph["nodes"].items() if v == source),
        None
    )

    target_id = next(
        (n for n, v in graph["nodes"].items() if v == target),
        None
    )

    print(f"Try To Connect: {source} ({source_id}) -> {target} ({target_id})")

    if source_id is None or target_id is None:
        raise ValueError(f"Node nicht gefunden: {source} -> {target}")

    source_ports = {
        v["name"].split("_", 1)[1]: int(n)
        for n, v in graph["ports"].items()
        if v["node_id"] == source_id
        and get_port_direction(v["name"]) == "output"
    }

    target_ports = {
        v["name"].split("_", 1)[1]: int(n)
        for n, v in graph["ports"].items()
        if v["node_id"] == target_id
        and get_port_direction(v["name"]) == "input"
    }

    pairs = [
        (source_ports[channel], target_ports[channel])
        for channel in source_ports.keys() & target_ports.keys()
    ]

    print(f"Pairs:\n {"\n ".join([f"{a} -> {b}" for a, b in pairs])}")

    for source_port, target_port in pairs:
        connect(source_port, target_port)

    return pairs
    
    
    
def disconnect_node(to_disconnect: str):
    graph = get_graph()

    for name, value in graph["links"].items():
        if (
            value["output_node_name"] == to_disconnect
            or value["input_node_name"] == to_disconnect
        ):
            print(f"Disconnecting: {to_disconnect} ({name})")

            if not conf["dry_run"]:
                res = subprocess.run(
                    ["pw-link", "-d", str(name)],
                    capture_output=True,
                    text=True
                )

                if res.returncode != 0:
                    print(f"Disconnect failed: {res.stderr}")
                    
                    
def start_band_eq():
    return subprocess.Popen(["band_eq_runner"])

def test_for(node_name, timeout=10):
    start = time.monotonic()

    while timeout is None or time.monotonic() - start < timeout:
        graph = get_graph()

        if node_name in graph["nodes"].values():
            return True

        time.sleep(0.1)

    return False

if __name__ == "__main__":
    band_eq = None
    global LOGGER
    LOGGER = None
    try:
        fill_conf()
        LOGGER = LoggerStd(conf["verbos"])
        graph = get_graph()
        if conf["verbos"]:
            with open("test.json", "w") as f:
                json.dump(graph, f, indent=2)

        if not test_for("spotify", timeout=None):
            raise TimeoutError("Spotify wurde nicht gestartet")

        band_eq = start_band_eq()

        if not test_for("band-eq-dsp"):
            raise TimeoutError("Band EQ wurde nicht gestartet")

        o_print("Disconecting 'spotify'")
        disconnect_node("spotify")
        o_print("Disconecting 'band-eq-dsp'")
        disconnect_node("band-eq-dsp")
        o_print("Contecting 'spotify'")
        connect_nodes("spotify", "band-eq-dsp")
        o_print("Contecting 'band-eq-dsp'")
        connect_nodes("band-eq-dsp", graph["default"]["node_name"])

        exit_code = band_eq.wait()
        exit(exit_code)
        

    except KeyboardInterrupt:
        if band_eq:
            band_eq.terminate()
        exit(0)

    except Exception as e:
        import traceback
        traceback.print_exception(e)
        exit(1)
    
    finally:
        if LOGGER:
            LOGGER.delete()