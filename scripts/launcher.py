import subprocess
import json

def start_band_eq():
    subprocess.Popen(["./band_eq_runner"])
    
    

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
    #subprocess.run(["pw-link", i, o])
    

def connect_eq(i, o):
    graph = get_graph()
    in_id = [n for n, v in graph["nodes"].items() if v == i][0]
    out_ports_in = [{v["name"].split("_")[-1]:n} for n, v in graph["ports"].items() if v["node_id"] == in_id and v["name"].startswith("out")]
    
    out_id = [n for n, v in graph["nodes"].items() if v == o][0]
    in_ports_out = [{v["name"].split("_")[-1]:n}  for n, v in graph["ports"].items() if v["node_id"] == out_id and v["name"].startswith("in")]
    
    print(f"{i} ({in_id}):\n  {out_ports_in}\n({out_id}):\n  {in_ports_out}")
    
    
    
def disconnect_node(to_disconnect: str):
    graph = get_graph()
    for name, value in [(n, v) for n, v in graph["links"].items() if v["output_node_name"] == to_disconnect]:
        print(f"{name}: {value["output_node_name"]} ")
        #subprocess.run(["pw-link", "-d", str(name)])




if __name__ == "__main__":
    graph = get_graph()
    with open("test.json", "w") as f:
        json.dump(graph, f, indent=2)
        
    connect_eq("spotify", "band-eq-dsp")